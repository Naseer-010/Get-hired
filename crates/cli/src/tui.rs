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
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, Wrap};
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
    FollowupRepo, LearningRepo, OpportunityRepo, ProfileRepo, SentMessageRepo,
};
use get_hired_store::Database;

use crate::config::{mask_secret, AppConfig};
use crate::runtime;
use crate::terminal_ui::{centered, surface, INK, MUTED, PANEL, SELECTION, SIGNAL, TEXT, WORDMARK};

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
    const ALL: [Self; 7] = [
        Self::Dashboard,
        Self::Opportunities,
        Self::DraftsTracking,
        Self::Applications,
        Self::ProfileEvidence,
        Self::ConfigKeys,
        Self::AuditLog,
    ];

    fn title(self) -> &'static str {
        [
            "Home",
            "Opportunities",
            "Drafts",
            "Applications",
            "Profile",
            "Integrations",
            "Audit",
        ][self.index()]
    }

    fn command(self) -> &'static str {
        [
            "/home",
            "/opportunities",
            "/drafts",
            "/applications",
            "/profile",
            "/integrations",
            "/audit",
        ][self.index()]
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
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    fn prev(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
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
        let paused = LearningRepo::state(db.pool(), "service:paused")
            .await?
            .as_deref()
            == Some("true");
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
            paused,
            profile,
            evidence,
            opportunities,
            selected_detail,
            drafts,
            applications,
            answer_bank,
            sent_messages,
            followups,
            opportunity_count,
            audit,
            status_msg: String::new(),
        })
    }

    async fn refresh(&mut self, db: &Database) {
        match Self::load(db).await {
            Ok(fresh) => {
                let tab = self.active_tab;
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
    let _screen = RestoreScreen;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    event_loop(&mut terminal, config, db, &pipeline, &mut state, faux).await
}

struct RestoreScreen;

impl Drop for RestoreScreen {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
    }
}

#[derive(Default)]
struct Palette {
    query: String,
    selected: usize,
}

impl Palette {
    fn matches(&self) -> Vec<Tab> {
        let query = self.query.to_lowercase();
        Tab::ALL
            .into_iter()
            .filter(|tab| {
                tab.command().contains(&query) || tab.title().to_lowercase().contains(&query)
            })
            .collect()
    }
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    config: &AppConfig,
    db: &Database,
    pipeline: &Arc<Pipeline>,
    state: &mut TuiState,
    faux: bool,
) -> Result<()> {
    let mut palette: Option<Palette> = None;
    loop {
        terminal.draw(|f| {
            draw_ui(f, config, state, faux);
            if let Some(palette) = &palette {
                draw_palette(f, palette);
            }
        })?;

        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Release
                    || (key.kind == KeyEventKind::Repeat
                        && !matches!(
                            key.code,
                            KeyCode::Down
                                | KeyCode::Up
                                | KeyCode::PageUp
                                | KeyCode::PageDown
                                | KeyCode::Backspace
                                | KeyCode::Char('j' | 'k')
                        ))
                {
                    continue;
                }
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                if ctrl && key.code == KeyCode::Char('c') {
                    return Ok(());
                }
                if let Some(menu) = palette.as_mut() {
                    match key.code {
                        KeyCode::Esc => palette = None,
                        KeyCode::Enter => {
                            if let Some(tab) = menu.matches().get(menu.selected) {
                                state.active_tab = *tab;
                                state.scroll = 0;
                                palette = None;
                            }
                        }
                        KeyCode::Up => menu.selected = menu.selected.saturating_sub(1),
                        KeyCode::Down => {
                            menu.selected =
                                (menu.selected + 1).min(menu.matches().len().saturating_sub(1))
                        }
                        KeyCode::Backspace => {
                            menu.query.pop();
                            menu.selected = 0;
                        }
                        KeyCode::Char(ch)
                            if !key
                                .modifiers
                                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                        {
                            menu.query.push(ch);
                            menu.selected = 0;
                        }
                        _ => {}
                    }
                    continue;
                }
                if (ctrl && key.code == KeyCode::Char('p')) || key.code == KeyCode::Char('/') {
                    palette = Some(Palette::default());
                    continue;
                }
                if ctrl || key.modifiers.contains(KeyModifiers::ALT) {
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
                    KeyCode::Char(digit @ '1'..='7') => {
                        state.active_tab = Tab::ALL[(digit as u8 - b'1') as usize];
                        state.scroll = 0;
                    }
                    KeyCode::PageDown => {
                        state.scroll = state
                            .scroll
                            .saturating_add(4)
                            .min(state.audit.len().max(state.evidence.len()).max(32))
                    }
                    KeyCode::PageUp => state.scroll = state.scroll.saturating_sub(4),
                    KeyCode::Down | KeyCode::Char('j') => match state.active_tab {
                        Tab::Opportunities => {
                            state.move_opp_selection(db, 1).await;
                            state.scroll = 0;
                        }
                        Tab::DraftsTracking => {
                            state.move_draft_selection(1);
                            state.scroll = 0;
                        }
                        Tab::Applications => {
                            state.move_app_selection(1);
                            state.scroll = 0;
                        }
                        _ => {
                            state.scroll = state
                                .scroll
                                .saturating_add(1)
                                .min(state.audit.len().max(state.evidence.len()))
                        }
                    },
                    KeyCode::Up | KeyCode::Char('k') => match state.active_tab {
                        Tab::Opportunities => {
                            state.move_opp_selection(db, -1).await;
                            state.scroll = 0;
                        }
                        Tab::DraftsTracking => {
                            state.move_draft_selection(-1);
                            state.scroll = 0;
                        }
                        Tab::Applications => {
                            state.move_app_selection(-1);
                            state.scroll = 0;
                        }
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

fn draw_ui(f: &mut Frame, config: &AppConfig, state: &TuiState, faux: bool) {
    let area = f.area();
    f.render_widget(
        Block::default().style(Style::default().bg(INK).fg(TEXT)),
        area,
    );
    if area.width < 36 || area.height < 12 {
        f.render_widget(
            Paragraph::new("Resize to at least 36 × 12.\nPress q to exit.")
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(TEXT)),
            area,
        );
        return;
    }
    let area = area.inner(Margin {
        horizontal: 2,
        vertical: 0,
    });
    let [header, content, status, footer] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let mode = if faux {
        "OFFLINE DEMO"
    } else if config.dry_run || config.safety.dry_run {
        "DRY RUN"
    } else {
        "LIVE · APPROVAL REQUIRED"
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                "Get Hired",
                Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  /  {}   ·   {mode}", state.active_tab.title()),
                Style::default().fg(MUTED),
            ),
        ])),
        header,
    );
    if header.height >= 2 {
        let mut tabs = Vec::new();
        let show_all = header.width >= 91;
        for tab in Tab::ALL {
            let label = if show_all {
                tab.title()
            } else if tab == state.active_tab {
                tab.title()
            } else {
                ""
            };
            let style = if tab == state.active_tab {
                Style::default().bg(SELECTION).fg(SIGNAL)
            } else {
                Style::default().fg(MUTED)
            };
            tabs.push(Span::styled(
                if label.is_empty() {
                    format!(" {} ", tab.index() + 1)
                } else {
                    format!(" {} {label} ", tab.index() + 1)
                },
                style,
            ));
            tabs.push(Span::raw(" "));
        }
        f.render_widget(
            Paragraph::new(Line::from(tabs)),
            Rect::new(header.x, header.y + 1, header.width, 1),
        );
    }

    match state.active_tab {
        Tab::Dashboard => draw_dashboard(f, content, state),
        Tab::Opportunities => draw_opportunities(f, content, state),
        Tab::DraftsTracking => draw_drafts_tracking(f, content, state),
        Tab::Applications => draw_applications(f, content, state),
        Tab::ProfileEvidence => draw_profile_evidence(f, content, state),
        Tab::ConfigKeys => draw_config_keys(f, content, config),
        Tab::AuditLog => draw_audit_log(f, content, state),
    }
    let actions = match state.active_tab {
        Tab::DraftsTracking => "↑↓ select  PgUp/PgDn read  a approve  x skip",
        Tab::Applications => "↑↓ select  PgUp/PgDn read  a approve  x skip  c complete",
        Tab::Opportunities => "↑↓ select  PgUp/PgDn read details",
        _ => "r refresh  p pause/resume",
    };
    f.render_widget(
        Paragraph::new(if state.status_msg.is_empty() {
            actions
        } else {
            &state.status_msg
        })
        .style(Style::default().fg(MUTED)),
        status,
    );
    let navigation = if footer.width >= 57 {
        " Tab switch view  / or Ctrl+P commands  q exit "
    } else {
        " Tab views  / commands  q exit "
    };
    f.render_widget(
        Paragraph::new(navigation).style(Style::default().fg(SIGNAL).bg(PANEL)),
        footer,
    );
}

fn draw_dashboard(f: &mut Frame, area: Rect, state: &TuiState) {
    let pending = state
        .drafts
        .iter()
        .filter(|draft| draft.status == "pending_approval")
        .count();
    let (title, profile) = (
        if state.paused {
            "BACKGROUND WORK PAUSED"
        } else {
            "CAREER WORKSPACE"
        },
        state
            .profile
            .as_ref()
            .map(|profile| profile.name.as_str())
            .unwrap_or("No profile loaded"),
    );
    let accent = Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(MUTED);
    let mut lines = Vec::new();
    if area.width >= 44 && area.height >= 16 {
        lines.extend(WORDMARK.iter().map(|line| Line::styled(*line, accent)));
        lines.push(Line::raw(""));
    }
    lines.push(Line::styled(title, accent));
    lines.push(Line::styled(
        format!("{profile}  ·  {} evidence entries", state.evidence.len()),
        dim,
    ));
    lines.push(Line::raw(""));
    lines.push(Line::from(format!(
        "{} opportunities    {} drafts pending    {} applications",
        state.opportunity_count,
        pending,
        state.applications.len()
    )));
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "/opportunities   /drafts   /applications",
        accent,
    ));
    lines.push(Line::styled(
        "Use get-hired chat to run a search or change settings.",
        dim,
    ));
    let padding = area.height.saturating_sub(lines.len() as u16) / 2;
    let center = Rect::new(area.x, area.y + padding, area.width, area.height - padding);
    f.render_widget(centered(lines).wrap(Wrap { trim: true }), center);
}

fn draw_palette(f: &mut Frame, palette: &Palette) {
    let area = f.area();
    let (width, height) = (area.width.min(63), area.height.min(12));
    let bounds = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 3,
        width,
        height,
    );
    let mut lines = vec![
        Line::styled(
            format!(
                " › {}",
                if palette.query.is_empty() {
                    "Filter commands"
                } else {
                    &palette.query
                }
            ),
            Style::default().fg(SIGNAL),
        ),
        Line::raw(""),
    ];
    let results = palette.matches();
    let capacity = height.saturating_sub(5) as usize;
    let offset = palette.selected.saturating_sub(capacity.saturating_sub(1));
    for (index, tab) in results.iter().enumerate().skip(offset).take(capacity) {
        let style = if palette.selected == index {
            Style::default().fg(TEXT).bg(SELECTION)
        } else {
            Style::default().fg(MUTED)
        };
        lines.push(Line::styled(
            format!(" {:<16} {}", tab.command(), tab.title()),
            style,
        ));
    }
    if results.is_empty() {
        lines.push(Line::styled(
            " No matching views",
            Style::default().fg(MUTED),
        ));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        " ↑↓ select    Enter open    Esc close",
        Style::default().fg(MUTED),
    ));
    f.render_widget(Clear, bounds);
    f.render_widget(
        Paragraph::new(lines).block(surface(" Command palette ")),
        bounds,
    );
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
        .skip(
            state
                .selected_opp
                .saturating_sub(rows[0].height.saturating_sub(3) as usize),
        )
        .map(|(i, o)| {
            let style = if i == state.selected_opp {
                Style::default().bg(SELECTION).fg(TEXT)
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
            Constraint::Fill(3),
            Constraint::Length(5),
            Constraint::Fill(2),
            Constraint::Fill(3),
            Constraint::Fill(7),
        ],
    )
    .header(
        Row::new(vec!["Stage", "Score", "Source", "Company", "Title"])
            .style(Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD)),
    )
    .block(surface(format!(
        " Opportunities ({}, use j/k to inspect) ",
        state.opportunities.len()
    )));
    f.render_widget(table, rows[0]);

    let detail_lines = if let Some(opp) = state.opportunities.get(state.selected_opp) {
        let mut lines = vec![
            Line::from(Span::styled(
                format!("{} — {}", opp.company, opp.title),
                Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
        .scroll((state.scroll.min(u16::MAX as usize) as u16, 0))
        .block(surface(" Role details "))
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
        .skip(
            state
                .selected_draft
                .saturating_sub(rows[0].height.saturating_sub(3) as usize),
        )
        .map(|(i, d)| {
            let style = if i == state.selected_draft {
                Style::default().bg(SELECTION).fg(TEXT)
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
            Constraint::Fill(3),
            Constraint::Fill(2),
            Constraint::Fill(6),
            Constraint::Fill(4),
        ],
    )
    .header(
        Row::new(vec!["Status", "Channel", "Subject", "Hook"])
            .style(Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD)),
    )
    .block(surface(format!(
        " Outreach drafts ({}) ",
        state.drafts.len()
    )));
    f.render_widget(draft_table, rows[0]);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(rows[1]);

    let preview_lines = if let Some(d) = state.drafts.get(state.selected_draft) {
        let mut lines = vec![
            Line::from(Span::styled(
                format!("Draft {} [{}]", d.id, d.status),
                Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
            )),
            Line::from(format!(
                "Subject: {}",
                d.subject.as_deref().unwrap_or("(none)")
            )),
            Line::from(""),
        ];
        lines.extend(d.body.lines().map(Line::raw));
        lines
    } else {
        vec![Line::from(
            "No drafts yet. Run `get-hired run --stages discover,score,research,draft --faux`.",
        )]
    };

    let preview = Paragraph::new(preview_lines)
        .scroll((state.scroll.min(u16::MAX as usize) as u16, 0))
        .block(surface(" Draft preview "))
        .wrap(Wrap { trim: false });
    f.render_widget(preview, bottom[0]);

    let mut track_lines = vec![Line::from(Span::styled(
        format!(
            "Sent Messages ({}) & Follow-ups ({})",
            state.sent_messages.len(),
            state.followups.len()
        ),
        Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
        .block(surface(" Reply & Follow-up Tracking "))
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
        .skip(
            state
                .selected_app
                .saturating_sub(rows[0].height.saturating_sub(3) as usize),
        )
        .map(|(i, app)| {
            let style = if i == state.selected_app {
                Style::default().bg(SELECTION).fg(TEXT)
            } else {
                Style::default()
            };
            let opp_label = state
                .opportunities
                .iter()
                .find(|o| o.id == app.opportunity_id)
                .map(|o| format!("{} @ {}", o.title, o.company))
                .unwrap_or_else(|| app.opportunity_id.chars().take(8).collect());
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
            Constraint::Fill(3),
            Constraint::Fill(2),
            Constraint::Fill(6),
            Constraint::Fill(4),
        ],
    )
    .header(
        Row::new(vec!["Status", "Platform", "Role & Company", "Screenshot"])
            .style(Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD)),
    )
    .block(surface(format!(
        " Applications ({}) ",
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
                Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
        .scroll((state.scroll.min(u16::MAX as usize) as u16, 0))
        .block(surface(" Filled Form & Screenshot "))
        .wrap(Wrap { trim: false });
    f.render_widget(detail, bottom[0]);

    let mut bank_lines = vec![Line::from(Span::styled(
        format!("Saved Answer Bank ({} entries)", state.answer_bank.len()),
        Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
        .block(surface(" Answer Bank (Sensitive & Custom Qs) "))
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
        .block(surface(" User Profile "))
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
        Row::new(vec!["Category", "Claim", "Source", "Emb"])
            .style(Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD)),
    )
    .block(surface(format!(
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
            Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
            Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
            Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
            Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
            Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
            Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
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
        .block(surface(
            " BYO API Keys, Telegram, Gmail, Apply, MCP & Schedule ",
        ))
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
        Row::new(vec!["Timestamp", "Event", "Opportunity", "Data"])
            .style(Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD)),
    )
    .block(surface(format!(
        " Audit Log ({} entries, offset {}) ",
        state.audit.len(),
        state.scroll
    )));
    f.render_widget(table, area);
}
