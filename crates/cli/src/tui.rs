//! Interactive Terminal UI (TUI) dashboard using ratatui + crossterm.
//!
//! Provides live inspection of workspace status, discovered/scored/researched
//! opportunities with dossier hooks, outreach drafts + reply/follow-up tracking
//! (with interactive Approve `[a]` and Skip `[x]` via `ApprovalGate`), profile &
//! evidence bank, BYO LLM / Telegram / Gmail OAuth2 settings, and audit log.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, Tabs, Wrap};
use ratatui::{Frame, Terminal};

use get_hired_core::profile::UserProfile;
use get_hired_core::types::{Contact, Dossier};
use get_hired_pipeline::Pipeline;
use get_hired_store::models::{
    AnswerBankRow, ApplicationRow, AuditLogRow, DraftRow, EvidenceRow, FollowupRow, OpportunityRow,
    SentMessageRow,
};
use get_hired_store::repos::{
    AnswerBankRepo, ApplicationRepo, AuditRepo, ContactRepo, DossierRepo, DraftRepo, EvidenceRepo,
    FollowupRepo, OpportunityRepo, ProfileRepo, SentMessageRepo,
};
use get_hired_store::Database;

use crate::config::{mask_secret, AppConfig};
use crate::runtime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    Opportunities,
    DraftsTracking,
    Applications,
    ProfileEvidence,
    ConfigKeys,
    AuditLog,
}

impl Tab {
    fn titles() -> Vec<&'static str> {
        vec![
            "[1] Dashboard",
            "[2] Opportunities",
            "[3] Drafts",
            "[4] Applications",
            "[5] Profile",
            "[6] Integrations",
            "[7] Audit Log",
        ]
    }

    fn index(self) -> usize {
        match self {
            Self::Dashboard => 0,
            Self::Opportunities => 1,
            Self::DraftsTracking => 2,
            Self::Applications => 3,
            Self::ProfileEvidence => 4,
            Self::ConfigKeys => 5,
            Self::AuditLog => 6,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Dashboard => Self::Opportunities,
            Self::Opportunities => Self::DraftsTracking,
            Self::DraftsTracking => Self::Applications,
            Self::Applications => Self::ProfileEvidence,
            Self::ProfileEvidence => Self::ConfigKeys,
            Self::ConfigKeys => Self::AuditLog,
            Self::AuditLog => Self::Dashboard,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Dashboard => Self::AuditLog,
            Self::Opportunities => Self::Dashboard,
            Self::DraftsTracking => Self::Opportunities,
            Self::Applications => Self::DraftsTracking,
            Self::ProfileEvidence => Self::Applications,
            Self::ConfigKeys => Self::ProfileEvidence,
            Self::AuditLog => Self::ConfigKeys,
        }
    }
}

struct OpportunityDetail {
    dossier: Option<Dossier>,
    contacts: Vec<Contact>,
}

struct TuiState {
    active_tab: Tab,
    scroll: usize,
    selected_opp: usize,
    selected_draft: usize,
    selected_app: usize,
    paused: bool,
    profile: Option<UserProfile>,
    evidence: Vec<EvidenceRow>,
    opportunities: Vec<OpportunityRow>,
    selected_detail: Option<OpportunityDetail>,
    drafts: Vec<DraftRow>,
    applications: Vec<ApplicationRow>,
    answer_bank: Vec<AnswerBankRow>,
    sent_messages: Vec<SentMessageRow>,
    followups: Vec<FollowupRow>,
    stage_counts: Vec<(String, i64)>,
    opportunity_count: i64,
    audit: Vec<AuditLogRow>,
    status_msg: String,
}

impl TuiState {
    async fn load(db: &Database) -> Result<Self> {
        let profile = ProfileRepo::load(db.pool()).await?;
        let evidence = EvidenceRepo::all(db.pool()).await?;
        let opportunities = OpportunityRepo::recent(db.pool(), 50).await?;
        let drafts = DraftRepo::recent(db.pool(), 50).await?;
        let applications = ApplicationRepo::recent(db.pool(), 50).await?;
        let answer_bank = AnswerBankRepo::all(db.pool()).await?;
        let sent_messages = SentMessageRepo::recent(db.pool(), 30).await?;
        let followups = FollowupRepo::recent(db.pool(), 30).await?;
        let stage_counts = OpportunityRepo::count_by_stage(db.pool()).await?;
        let opportunity_count = OpportunityRepo::count_total(db.pool()).await?;
        let audit = AuditRepo::recent(db.pool(), 50).await?;

        let selected_detail = if let Some(first) = opportunities.first() {
            Some(load_detail(db, &first.id).await)
        } else {
            None
        };

        Ok(Self {
            active_tab: Tab::Dashboard,
            scroll: 0,
            selected_opp: 0,
            selected_draft: 0,
            selected_app: 0,
            paused: false,
            profile,
            evidence,
            opportunities,
            selected_detail,
            drafts,
            applications,
            answer_bank,
            sent_messages,
            followups,
            stage_counts,
            opportunity_count,
            audit,
            status_msg: "Ready • [Tab/1-7] tabs | [j/k] scroll | [a] approve | [c] manual complete | [x] skip | [p] pause | [r] refresh | [q] quit"
                .to_string(),
        })
    }

    async fn refresh(&mut self, db: &Database) {
        match Self::load(db).await {
            Ok(fresh) => {
                let tab = self.active_tab;
                let paused = self.paused;
                let sel_opp = self
                    .selected_opp
                    .min(fresh.opportunities.len().saturating_sub(1));
                let sel_draft = self
                    .selected_draft
                    .min(fresh.drafts.len().saturating_sub(1));
                let sel_app = self
                    .selected_app
                    .min(fresh.applications.len().saturating_sub(1));
                *self = fresh;
                self.active_tab = tab;
                self.paused = paused;
                self.selected_opp = sel_opp;
                self.selected_draft = sel_draft;
                self.selected_app = sel_app;
                if let Some(opp) = self.opportunities.get(self.selected_opp) {
                    self.selected_detail = Some(load_detail(db, &opp.id).await);
                }
                self.status_msg = "Refreshed from SQLite database".to_string();
            }
            Err(e) => {
                self.status_msg = format!("Refresh error: {}", e);
            }
        }
    }

    async fn move_opp_selection(&mut self, db: &Database, delta: isize) {
        if self.opportunities.is_empty() {
            return;
        }
        let max_idx = self.opportunities.len() - 1;
        let next = (self.selected_opp as isize + delta).clamp(0, max_idx as isize) as usize;
        if next != self.selected_opp {
            self.selected_opp = next;
            if let Some(opp) = self.opportunities.get(next) {
                self.selected_detail = Some(load_detail(db, &opp.id).await);
            }
        }
    }

    fn move_draft_selection(&mut self, delta: isize) {
        if self.drafts.is_empty() {
            return;
        }
        let max_idx = self.drafts.len() - 1;
        self.selected_draft =
            (self.selected_draft as isize + delta).clamp(0, max_idx as isize) as usize;
    }

    fn move_app_selection(&mut self, delta: isize) {
        if self.applications.is_empty() {
            return;
        }
        let max_idx = self.applications.len() - 1;
        self.selected_app =
            (self.selected_app as isize + delta).clamp(0, max_idx as isize) as usize;
    }
}

async fn load_detail(db: &Database, opp_id: &str) -> OpportunityDetail {
    let dossier = DossierRepo::get_by_opportunity(db.pool(), opp_id)
        .await
        .ok()
        .flatten();
    let contacts = ContactRepo::for_opportunity(db.pool(), opp_id)
        .await
        .unwrap_or_default();
    OpportunityDetail { dossier, contacts }
}

/// Launch the interactive ratatui TUI dashboard.
pub async fn run_tui(config: &AppConfig, db: &Database, faux: bool) -> Result<()> {
    let mut state = TuiState::load(db).await?;
    let (pipeline, _) = runtime::build_pipeline(config, db, faux, None).await?;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = event_loop(&mut terminal, config, db, &pipeline, &mut state).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    config: &AppConfig,
    db: &Database,
    pipeline: &Arc<Pipeline>,
    state: &mut TuiState,
) -> Result<()> {
    loop {
        terminal.draw(|f| draw_ui(f, config, state))?;

        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                    KeyCode::Tab | KeyCode::Right => {
                        state.active_tab = state.active_tab.next();
                        state.scroll = 0;
                    }
                    KeyCode::BackTab | KeyCode::Left => {
                        state.active_tab = state.active_tab.prev();
                        state.scroll = 0;
                    }
                    KeyCode::Char('1') => {
                        state.active_tab = Tab::Dashboard;
                        state.scroll = 0;
                    }
                    KeyCode::Char('2') => {
                        state.active_tab = Tab::Opportunities;
                        state.scroll = 0;
                    }
                    KeyCode::Char('3') => {
                        state.active_tab = Tab::DraftsTracking;
                        state.scroll = 0;
                    }
                    KeyCode::Char('4') => {
                        state.active_tab = Tab::Applications;
                        state.scroll = 0;
                    }
                    KeyCode::Char('5') => {
                        state.active_tab = Tab::ProfileEvidence;
                        state.scroll = 0;
                    }
                    KeyCode::Char('6') => {
                        state.active_tab = Tab::ConfigKeys;
                        state.scroll = 0;
                    }
                    KeyCode::Char('7') => {
                        state.active_tab = Tab::AuditLog;
                        state.scroll = 0;
                    }
                    KeyCode::Down | KeyCode::Char('j') => match state.active_tab {
                        Tab::Opportunities => state.move_opp_selection(db, 1).await,
                        Tab::DraftsTracking => state.move_draft_selection(1),
                        Tab::Applications => state.move_app_selection(1),
                        _ => state.scroll = state.scroll.saturating_add(1),
                    },
                    KeyCode::Up | KeyCode::Char('k') => match state.active_tab {
                        Tab::Opportunities => state.move_opp_selection(db, -1).await,
                        Tab::DraftsTracking => state.move_draft_selection(-1),
                        Tab::Applications => state.move_app_selection(-1),
                        _ => state.scroll = state.scroll.saturating_sub(1),
                    },
                    KeyCode::Char('a') if state.active_tab == Tab::DraftsTracking => {
                        if let Some(draft) = state.drafts.get(state.selected_draft).cloned() {
                            match pipeline
                                .approve_draft(&draft.id, "tui:operator", "tui")
                                .await
                            {
                                Ok(msg) => {
                                    state.refresh(db).await;
                                    state.status_msg = msg;
                                }
                                Err(e) => {
                                    state.status_msg = format!("Approve failed: {}", e);
                                }
                            }
                        }
                    }
                    KeyCode::Char('x') if state.active_tab == Tab::DraftsTracking => {
                        if let Some(draft) = state.drafts.get(state.selected_draft).cloned() {
                            match pipeline.skip_draft(&draft.id).await {
                                Ok(()) => {
                                    state.refresh(db).await;
                                    state.status_msg = format!("Skipped draft {}", draft.id);
                                }
                                Err(e) => {
                                    state.status_msg = format!("Skip failed: {}", e);
                                }
                            }
                        }
                    }
                    KeyCode::Char('a') if state.active_tab == Tab::Applications => {
                        if let Some(app) = state.applications.get(state.selected_app).cloned() {
                            match pipeline
                                .approve_application(&app.id, "tui:operator", "tui")
                                .await
                            {
                                Ok(msg) => {
                                    state.refresh(db).await;
                                    state.status_msg = msg;
                                }
                                Err(e) => {
                                    state.status_msg = format!("Approve app failed: {}", e);
                                }
                            }
                        }
                    }
                    KeyCode::Char('x') if state.active_tab == Tab::Applications => {
                        if let Some(app) = state.applications.get(state.selected_app).cloned() {
                            match pipeline.skip_application(&app.id).await {
                                Ok(()) => {
                                    state.refresh(db).await;
                                    state.status_msg = format!("Skipped application {}", app.id);
                                }
                                Err(e) => {
                                    state.status_msg = format!("Skip app failed: {}", e);
                                }
                            }
                        }
                    }
                    KeyCode::Char('c') if state.active_tab == Tab::Applications => {
                        if let Some(app) = state.applications.get(state.selected_app).cloned() {
                            match pipeline.mark_application_completed(&app.id).await {
                                Ok(()) => {
                                    state.refresh(db).await;
                                    state.status_msg =
                                        format!("Marked application {} completed", app.id);
                                }
                                Err(e) => {
                                    state.status_msg = format!("Complete app failed: {}", e);
                                }
                            }
                        }
                    }
                    KeyCode::Char('p') => {
                        state.paused = !state.paused;
                        pipeline.set_paused(state.paused).await;
                        let ev = if state.paused {
                            "pipeline_paused"
                        } else {
                            "pipeline_resumed"
                        };
                        let _ = AuditRepo::log(db.pool(), ev, None, None).await;
                        state.status_msg = format!(
                            "Pipeline {} (logged to audit_log)",
                            if state.paused { "PAUSED" } else { "RESUMED" }
                        );
                    }
                    KeyCode::Char('r') => {
                        state.refresh(db).await;
                    }
                    _ => {}
                }
            }
        }
    }
}

fn draw_ui(f: &mut Frame, config: &AppConfig, state: &TuiState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(f.area());

    let titles: Vec<Line> = Tab::titles()
        .iter()
        .map(|t| Line::from(Span::styled(*t, Style::default().fg(Color::Gray))))
        .collect();

    let tabs = Tabs::new(titles)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" get-hired • Agentic Job Harness "),
        )
        .select(state.active_tab.index())
        .highlight_style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
    f.render_widget(tabs, chunks[0]);

    match state.active_tab {
        Tab::Dashboard => draw_dashboard(f, chunks[1], config, state),
        Tab::Opportunities => draw_opportunities(f, chunks[1], state),
        Tab::DraftsTracking => draw_drafts_tracking(f, chunks[1], state),
        Tab::Applications => draw_applications(f, chunks[1], state),
        Tab::ProfileEvidence => draw_profile_evidence(f, chunks[1], state),
        Tab::ConfigKeys => draw_config_keys(f, chunks[1], config),
        Tab::AuditLog => draw_audit_log(f, chunks[1], state),
    }

    let footer = Paragraph::new(state.status_msg.as_str())
        .style(Style::default().fg(Color::DarkGray))
        .block(Block::default().borders(Borders::ALL).title(" Controls "));
    f.render_widget(footer, chunks[2]);
}

fn draw_dashboard(f: &mut Frame, area: Rect, config: &AppConfig, state: &TuiState) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let mode_str = if config.dry_run {
        "DRY-RUN (Safe)"
    } else {
        "LIVE"
    };
    let profile_name = state
        .profile
        .as_ref()
        .map(|p| p.name.as_str())
        .unwrap_or("(not ingested yet)");

    let stages_summary = if state.stage_counts.is_empty() {
        "none".to_string()
    } else {
        state
            .stage_counts
            .iter()
            .map(|(s, c)| format!("{}:{}", s, c))
            .collect::<Vec<_>>()
            .join(" | ")
    };

    let pending_drafts = state
        .drafts
        .iter()
        .filter(|d| d.status == "pending_approval")
        .count();
    let replies = state
        .sent_messages
        .iter()
        .filter(|m| m.reply_detected)
        .count();
    let pending_apps = state
        .applications
        .iter()
        .filter(|a| a.status == "pending_approval")
        .count();
    let submitted_apps = state
        .applications
        .iter()
        .filter(|a| a.status == "submitted")
        .count();

    let overview_lines = vec![
        Line::from(vec![
            Span::styled("Mode:            ", Style::default().fg(Color::Gray)),
            Span::styled(
                mode_str,
                Style::default()
                    .fg(if config.dry_run {
                        Color::Yellow
                    } else {
                        Color::Green
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  |  "),
            Span::styled(
                if state.paused { "PAUSED" } else { "ACTIVE" },
                Style::default()
                    .fg(if state.paused {
                        Color::Red
                    } else {
                        Color::Green
                    })
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(format!("Profile:         {}", profile_name)),
        Line::from(format!("Evidence Bank:   {} entries", state.evidence.len())),
        Line::from(format!(
            "Opportunities:   {} total ({})",
            state.opportunity_count, stages_summary
        )),
        Line::from(format!(
            "Outreach:        {} drafts ({} pending) | {} sent | {} replies",
            state.drafts.len(),
            pending_drafts,
            state.sent_messages.len(),
            replies
        )),
        Line::from(format!(
            "Applications:    {} total ({} pending, {} submitted) | {} answers",
            state.applications.len(),
            pending_apps,
            submitted_apps,
            state.answer_bank.len()
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Enabled Discovery Sources",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "  YC Directory: {} | HN Who is Hiring: {}",
            config.sources.yc_enabled, config.sources.hn_enabled
        )),
        Line::from(format!(
            "  ATS Boards:   GH({}) Lever({}) Ashby({}) Workable({})",
            config.sources.greenhouse_boards.len(),
            config.sources.lever_companies.len(),
            config.sources.ashby_boards.len(),
            config.sources.workable_accounts.len()
        )),
        Line::from(format!(
            "  RSS Feeds:    {}",
            config.sources.rss_feeds.len()
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Build Roadmap Status",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from("  [x] Goal 1: Core, LLM + Faux, SQLite, Profile & Evidence"),
        Line::from("  [x] Goal 2: YC/HN/ATS/RSS Sources, Scoring, Dossier, Telegram Digest"),
        Line::from("  [x] Goal 3: Drafting, Approval Gate, Gmail Send, Follow-ups & Replies"),
        Line::from("  [x] Goal 4: Browser Auto-Apply (Greenhouse, Lever, Ashby)"),
        Line::from("  [x] Goal 5: Plugin API Freeze & MCP Support"),
    ];

    let left = Paragraph::new(overview_lines)
        .block(Block::default().borders(Borders::ALL).title(" Overview "))
        .wrap(Wrap { trim: false });
    f.render_widget(left, cols[0]);

    let opp_rows: Vec<Row> = state
        .opportunities
        .iter()
        .take(15)
        .map(|o| {
            Row::new(vec![
                Cell::from(o.stage.clone()),
                Cell::from(o.company.clone()),
                Cell::from(o.title.clone()),
                Cell::from(
                    o.score
                        .map(|s| format!("{:.0}%", s * 100.0))
                        .unwrap_or_else(|| "-".to_string()),
                ),
            ])
        })
        .collect();

    let table = Table::new(
        opp_rows,
        [
            Constraint::Length(14),
            Constraint::Length(16),
            Constraint::Min(16),
            Constraint::Length(6),
        ],
    )
    .header(
        Row::new(vec!["Stage", "Company", "Title", "Score"]).style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Recent Opportunities "),
    );
    f.render_widget(table, cols[1]);
}

fn draw_opportunities(f: &mut Frame, area: Rect, state: &TuiState) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(area);

    let opp_rows: Vec<Row> = state
        .opportunities
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let style = if i == state.selected_opp {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            } else {
                Style::default()
            };
            Row::new(vec![
                Cell::from(o.stage.clone()),
                Cell::from(
                    o.score
                        .map(|s| format!("{:.0}%", s * 100.0))
                        .unwrap_or_else(|| "-".to_string()),
                ),
                Cell::from(o.source.clone()),
                Cell::from(o.company.clone()),
                Cell::from(o.title.clone()),
            ])
            .style(style)
        })
        .collect();

    let table = Table::new(
        opp_rows,
        [
            Constraint::Length(16),
            Constraint::Length(7),
            Constraint::Length(14),
            Constraint::Length(18),
            Constraint::Min(20),
        ],
    )
    .header(
        Row::new(vec!["Stage", "Score", "Source", "Company", "Title"]).style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(Block::default().borders(Borders::ALL).title(format!(
        " Opportunities ({}, use j/k to inspect) ",
        state.opportunities.len()
    )));
    f.render_widget(table, rows[0]);

    let detail_lines = if let Some(opp) = state.opportunities.get(state.selected_opp) {
        let mut lines = vec![
            Line::from(Span::styled(
                format!("{} — {}", opp.company, opp.title),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(format!("URL: {}", opp.url.as_deref().unwrap_or("(none)"))),
            Line::from(format!(
                "Location: {} | Stage: {} | Score: {}",
                opp.location.as_deref().unwrap_or("unspecified"),
                opp.stage,
                opp.score
                    .map(|s| format!("{:.2}", s))
                    .unwrap_or_else(|| "-".to_string())
            )),
        ];

        if let Some(ref reasons_raw) = opp.score_reasons {
            if let Ok(reasons) = serde_json::from_str::<Vec<String>>(reasons_raw) {
                if !reasons.is_empty() {
                    lines.push(Line::from(format!("Fit Reasons: {}", reasons.join("; "))));
                }
            }
        }

        if let Some(ref det) = state.selected_detail {
            if let Some(ref dossier) = det.dossier {
                if let Some(ref sum) = dossier.company_summary {
                    lines.push(Line::from(format!("Summary: {}", sum)));
                }
                if let Some(ref hook) = dossier.hook {
                    lines.push(Line::from(Span::styled(
                        format!("Outreach Hook: {}", hook),
                        Style::default().fg(Color::Green),
                    )));
                }
                if !dossier.tech_stack.is_empty() {
                    lines.push(Line::from(format!(
                        "Tech Stack: {}",
                        dossier.tech_stack.join(", ")
                    )));
                }
            }
            if !det.contacts.is_empty() {
                let c_str: Vec<String> = det
                    .contacts
                    .iter()
                    .map(|c| {
                        format!(
                            "{} ({})",
                            c.name,
                            c.email
                                .as_deref()
                                .or(c.twitter.as_deref())
                                .or(c.role.as_deref())
                                .unwrap_or("contact")
                        )
                    })
                    .collect();
                lines.push(Line::from(format!("Contacts: {}", c_str.join(", "))));
            }
        }
        lines
    } else {
        vec![Line::from(
            "No opportunities discovered yet. Run `get-hired run` (or `get-hired run --faux`).",
        )]
    };

    let detail = Paragraph::new(detail_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Opportunity & Dossier Inspector "),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(detail, rows[1]);
}

fn draw_drafts_tracking(f: &mut Frame, area: Rect, state: &TuiState) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let draft_rows: Vec<Row> = state
        .drafts
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let style = if i == state.selected_draft {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            } else {
                Style::default()
            };
            Row::new(vec![
                Cell::from(d.status.clone()),
                Cell::from(d.channel.clone()),
                Cell::from(d.subject.clone().unwrap_or_else(|| "(DM)".to_string())),
                Cell::from(d.hook.clone().unwrap_or_else(|| "-".to_string())),
            ])
            .style(style)
        })
        .collect();

    let draft_table = Table::new(
        draft_rows,
        [
            Constraint::Length(17),
            Constraint::Length(10),
            Constraint::Length(28),
            Constraint::Min(20),
        ],
    )
    .header(
        Row::new(vec!["Status", "Channel", "Subject", "Hook"]).style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(Block::default().borders(Borders::ALL).title(format!(
        " Outreach Drafts ({}, [a]=Approve & Send, [x]=Skip) ",
        state.drafts.len()
    )));
    f.render_widget(draft_table, rows[0]);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(rows[1]);

    let preview_lines = if let Some(d) = state.drafts.get(state.selected_draft) {
        vec![
            Line::from(Span::styled(
                format!("Draft {} [{}]", d.id, d.status),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(format!(
                "Subject: {}",
                d.subject.as_deref().unwrap_or("(none)")
            )),
            Line::from(""),
            Line::from(d.body.clone()),
        ]
    } else {
        vec![Line::from(
            "No drafts yet. Run `get-hired run --stages discover,score,research,draft --faux`.",
        )]
    };

    let preview = Paragraph::new(preview_lines)
        .block(Block::default().borders(Borders::ALL).title(" Draft Body "))
        .wrap(Wrap { trim: false });
    f.render_widget(preview, bottom[0]);

    let mut track_lines = vec![Line::from(Span::styled(
        format!(
            "Sent Messages ({}) & Follow-ups ({})",
            state.sent_messages.len(),
            state.followups.len()
        ),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))];
    for m in state.sent_messages.iter().take(6) {
        let reply_badge = if m.reply_detected {
            format!(
                "REPLY: {}",
                m.reply_snippet.as_deref().unwrap_or("received")
            )
        } else {
            "awaiting reply".to_string()
        };
        track_lines.push(Line::from(format!(
            "• {} -> {} [{}]",
            m.recipient_email,
            m.gmail_thread_id.as_deref().unwrap_or("-"),
            reply_badge
        )));
    }
    for fu in state.followups.iter().take(6) {
        track_lines.push(Line::from(format!(
            "  ↳ Follow-up #{} [{}] @ {}",
            fu.followup_number, fu.status, fu.scheduled_at
        )));
    }

    let tracker = Paragraph::new(track_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Reply & Follow-up Tracking "),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(tracker, bottom[1]);
}

fn draw_applications(f: &mut Frame, area: Rect, state: &TuiState) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let app_rows: Vec<Row> = state
        .applications
        .iter()
        .enumerate()
        .map(|(i, app)| {
            let style = if i == state.selected_app {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            } else {
                Style::default()
            };
            let opp_label = state
                .opportunities
                .iter()
                .find(|o| o.id == app.opportunity_id)
                .map(|o| format!("{} @ {}", o.title, o.company))
                .unwrap_or_else(|| {
                    app.opportunity_id[..8.min(app.opportunity_id.len())].to_string()
                });
            Row::new(vec![
                Cell::from(app.status.clone()),
                Cell::from(app.platform.clone()),
                Cell::from(opp_label),
                Cell::from(
                    app.screenshot_path
                        .clone()
                        .unwrap_or_else(|| "-".to_string()),
                ),
            ])
            .style(style)
        })
        .collect();

    let app_table = Table::new(
        app_rows,
        [
            Constraint::Length(17),
            Constraint::Length(12),
            Constraint::Length(28),
            Constraint::Min(20),
        ],
    )
    .header(
        Row::new(vec!["Status", "Platform", "Role & Company", "Screenshot"]).style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(Block::default().borders(Borders::ALL).title(format!(
        " ATS Applications ({}, [a]=Approve & Submit, [c]=Complete, [x]=Skip) ",
        state.applications.len()
    )));
    f.render_widget(app_table, rows[0]);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(rows[1]);

    let detail_lines = if let Some(app) = state.applications.get(state.selected_app) {
        let mut lines = vec![
            Line::from(Span::styled(
                format!("App {} [{} | {}]", app.id, app.platform, app.status),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(format!(
                "Screenshot: {}",
                app.screenshot_path.as_deref().unwrap_or("(none yet)")
            )),
            Line::from(format!(
                "Submitted:  {}",
                app.submitted_at.as_deref().unwrap_or("-")
            )),
            Line::from(""),
        ];
        if let Some(ref fd) = app.form_data {
            lines.push(Line::from(format!("Form Data: {}", fd)));
        }
        lines
    } else {
        vec![Line::from(
            "No ATS applications yet. Run `get-hired run --stages discover,score,research,apply`.",
        )]
    };

    let detail = Paragraph::new(detail_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Filled Form & Screenshot "),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(detail, bottom[0]);

    let mut bank_lines = vec![Line::from(Span::styled(
        format!("Saved Answer Bank ({} entries)", state.answer_bank.len()),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))];
    if state.answer_bank.is_empty() {
        bank_lines.push(Line::from(
            "Empty. Add entries via `get-hired answers add` or Telegram.",
        ));
    } else {
        for entry in state.answer_bank.iter().take(12) {
            let tag = if entry.is_sensitive {
                "[SENS]"
            } else {
                "[STD] "
            };
            bank_lines.push(Line::from(format!(
                "{} {} => {}",
                tag, entry.question_pattern, entry.answer
            )));
        }
    }
    let bank = Paragraph::new(bank_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Answer Bank (Sensitive & Custom Qs) "),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(bank, bottom[1]);
}

fn draw_profile_evidence(f: &mut Frame, area: Rect, state: &TuiState) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(7), Constraint::Min(6)])
        .split(area);

    let profile_text = match &state.profile {
        Some(p) => vec![
            Line::from(format!("Name:     {} ({})", p.name, p.email)),
            Line::from(format!(
                "Headline: {}",
                p.headline.as_deref().unwrap_or("-")
            )),
            Line::from(format!(
                "Location: {}",
                p.location.as_deref().unwrap_or("-")
            )),
            Line::from(format!("Skills:   {}", p.skills.join(", "))),
            Line::from(format!(
                "Counts:   {} experiences | {} projects | {} education",
                p.experiences.len(),
                p.projects.len(),
                p.education.len()
            )),
        ],
        None => vec![Line::from(
            "No profile ingested yet. Run: get-hired profile ingest <path>",
        )],
    };

    let top = Paragraph::new(profile_text)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" User Profile "),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(top, rows[0]);

    let ev_rows: Vec<Row> = state
        .evidence
        .iter()
        .skip(state.scroll)
        .map(|e| {
            let emb = if e.embedding.is_some() { "yes" } else { "no" };
            Row::new(vec![
                Cell::from(e.category.clone()),
                Cell::from(e.claim.clone()),
                Cell::from(e.source.clone()),
                Cell::from(emb),
            ])
        })
        .collect();

    let table = Table::new(
        ev_rows,
        [
            Constraint::Length(14),
            Constraint::Min(30),
            Constraint::Length(18),
            Constraint::Length(5),
        ],
    )
    .header(
        Row::new(vec!["Category", "Claim", "Source", "Emb"]).style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(Block::default().borders(Borders::ALL).title(format!(
        " Evidence Bank ({} entries, offset {}) ",
        state.evidence.len(),
        state.scroll
    )));
    f.render_widget(table, rows[1]);
}

fn draw_config_keys(f: &mut Frame, area: Rect, config: &AppConfig) {
    let lines = vec![
        Line::from(Span::styled(
            "Scoring LLM (cheap/fast filter) & Drafting LLM (strong writer)",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "  Scoring:   {} / {} (key: {})",
            config.scoring_llm.provider,
            config.scoring_llm.model,
            mask_secret(config.scoring_llm.api_key.as_deref())
        )),
        Line::from(format!(
            "  Drafting:  {} / {} (key: {})",
            config.drafting_llm.provider,
            config.drafting_llm.model,
            mask_secret(config.drafting_llm.api_key.as_deref())
        )),
        Line::from(format!(
            "  Embedding: {} / {} (key: {})",
            config.embedding_llm.provider,
            config.embedding_llm.model,
            mask_secret(config.embedding_llm.api_key.as_deref())
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Telegram Channel",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "  Enabled:   {} | Bot Token: {} | Chat ID: {}",
            config.telegram.enabled,
            mask_secret(config.telegram.bot_token.as_deref()),
            config
                .telegram
                .chat_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "(not set)".to_string())
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Gmail OAuth2",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "  Enabled:       {} | Sender: {}",
            config.gmail.enabled,
            config.gmail.sender_email.as_deref().unwrap_or("(not set)")
        )),
        Line::from(format!(
            "  Client ID:     {}",
            mask_secret(config.gmail.client_id.as_deref())
        )),
        Line::from(format!(
            "  Refresh Token: {}",
            mask_secret(config.gmail.refresh_token.as_deref())
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Cron Schedule & Safety",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "  Discover Cron: {}",
            config.schedule.discover_cron
        )),
        Line::from(format!("  Track Cron:    {}", config.schedule.track_cron)),
        Line::from(format!("  Digest Cron:   {}", config.schedule.digest_cron)),
        Line::from(format!(
            "  Daily Email Cap: {} | Max Followups: {} ({}d interval)",
            config.safety.daily_email_cap,
            config.safety.max_followups,
            config.safety.followup_interval_days
        )),
        Line::from(format!(
            "  Daily Apply Cap: {}",
            config.safety.daily_application_cap
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Browser Auto-Apply (Single Chromium Sidecar)",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "  Enabled:         {} | Headless: {}",
            config.apply.enabled, config.apply.headless
        )),
        Line::from(format!(
            "  Sidecar Script:  {}",
            config.apply.sidecar_script
        )),
        Line::from(format!(
            "  Chrome Binary:   {}",
            config.apply.chrome_path.as_deref().unwrap_or("(auto)")
        )),
        Line::from(format!(
            "  Screenshots Dir: {}",
            config.apply.screenshots_dir
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Plugin API & MCP Support (rmcp)",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "  Plugin API:      v{} (protocol {})",
            get_hired_plugin_api::PLUGIN_API_VERSION,
            get_hired_plugin_api::PLUGIN_PROTOCOL_VERSION
        )),
        Line::from(format!(
            "  MCP Client:      enabled={} | {} configured server(s)",
            config.mcp.enabled,
            config.mcp.servers.len()
        )),
        Line::from("  MCP Stdio Host:  `get-hired mcp serve` (read-only workspace tools)"),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" BYO API Keys, Telegram, Gmail, Apply, MCP & Schedule "),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(widget, area);
}

fn draw_audit_log(f: &mut Frame, area: Rect, state: &TuiState) {
    let rows: Vec<Row> = state
        .audit
        .iter()
        .skip(state.scroll)
        .map(|a| {
            Row::new(vec![
                Cell::from(a.created_at.clone()),
                Cell::from(a.event_kind.clone()),
                Cell::from(a.opportunity_id.clone().unwrap_or_else(|| "-".to_string())),
                Cell::from(a.data.clone().unwrap_or_else(|| "-".to_string())),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(20),
            Constraint::Length(22),
            Constraint::Length(16),
            Constraint::Min(24),
        ],
    )
    .header(
        Row::new(vec!["Timestamp", "Event", "Opportunity", "Data"]).style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(Block::default().borders(Borders::ALL).title(format!(
        " Audit Log ({} entries, offset {}) ",
        state.audit.len(),
        state.scroll
    )));
    f.render_widget(table, area);
}
