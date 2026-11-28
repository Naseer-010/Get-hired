//! Interactive Terminal UI (TUI) dashboard using ratatui + crossterm.
//!
//! Provides live inspection of workspace status, user profile, evidence bank,
//! BYO LLM & Telegram settings, and the append-only audit log.

use std::io;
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
use get_hired_store::models::{AuditLogRow, EvidenceRow, OpportunityRow};
use get_hired_store::repos::{AuditRepo, EvidenceRepo, OpportunityRepo, ProfileRepo};
use get_hired_store::Database;

use crate::config::{mask_secret, AppConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    ProfileEvidence,
    ConfigKeys,
    AuditLog,
}

impl Tab {
    fn titles() -> Vec<&'static str> {
        vec![
            "[1] Dashboard",
            "[2] Profile & Evidence",
            "[3] LLM & Telegram",
            "[4] Audit Log",
        ]
    }

    fn index(self) -> usize {
        match self {
            Self::Dashboard => 0,
            Self::ProfileEvidence => 1,
            Self::ConfigKeys => 2,
            Self::AuditLog => 3,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Dashboard => Self::ProfileEvidence,
            Self::ProfileEvidence => Self::ConfigKeys,
            Self::ConfigKeys => Self::AuditLog,
            Self::AuditLog => Self::Dashboard,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Dashboard => Self::AuditLog,
            Self::ProfileEvidence => Self::Dashboard,
            Self::ConfigKeys => Self::ProfileEvidence,
            Self::AuditLog => Self::ConfigKeys,
        }
    }
}

struct TuiState {
    active_tab: Tab,
    scroll: usize,
    profile: Option<UserProfile>,
    evidence: Vec<EvidenceRow>,
    opportunities: Vec<OpportunityRow>,
    opportunity_count: i64,
    audit: Vec<AuditLogRow>,
    status_msg: String,
}

impl TuiState {
    async fn load(db: &Database) -> Result<Self> {
        let profile = ProfileRepo::load(db.pool()).await?;
        let evidence = EvidenceRepo::all(db.pool()).await?;
        let opportunities = OpportunityRepo::recent(db.pool(), 10).await?;
        let opportunity_count = OpportunityRepo::count_total(db.pool()).await?;
        let audit = AuditRepo::recent(db.pool(), 50).await?;

        Ok(Self {
            active_tab: Tab::Dashboard,
            scroll: 0,
            profile,
            evidence,
            opportunities,
            opportunity_count,
            audit,
            status_msg: "Ready • Press [r] to refresh, [Tab] to switch views, [q] to quit"
                .to_string(),
        })
    }

    async fn refresh(&mut self, db: &Database) {
        match Self::load(db).await {
            Ok(fresh) => {
                let tab = self.active_tab;
                *self = fresh;
                self.active_tab = tab;
                self.status_msg = "Refreshed from SQLite database".to_string();
            }
            Err(e) => {
                self.status_msg = format!("Refresh error: {}", e);
            }
        }
    }
}

/// Launch the interactive ratatui TUI dashboard.
pub async fn run_tui(config: &AppConfig, db: &Database) -> Result<()> {
    let mut state = TuiState::load(db).await?;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = event_loop(&mut terminal, config, db, &mut state).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    config: &AppConfig,
    db: &Database,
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
                        state.active_tab = Tab::ProfileEvidence;
                        state.scroll = 0;
                    }
                    KeyCode::Char('3') => {
                        state.active_tab = Tab::ConfigKeys;
                        state.scroll = 0;
                    }
                    KeyCode::Char('4') => {
                        state.active_tab = Tab::AuditLog;
                        state.scroll = 0;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        state.scroll = state.scroll.saturating_add(1);
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        state.scroll = state.scroll.saturating_sub(1);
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
        ]),
        Line::from(format!("Profile:         {}", profile_name)),
        Line::from(format!("Evidence Bank:   {} entries", state.evidence.len())),
        Line::from(format!("Opportunities:   {} total", state.opportunity_count)),
        Line::from(format!("Audit Events:    {} recent", state.audit.len())),
        Line::from(""),
        Line::from(Span::styled(
            "Safety Caps",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Daily email cap:  {}", config.safety.daily_email_cap)),
        Line::from(format!(
            "  Daily apply cap:  {}",
            config.safety.daily_application_cap
        )),
        Line::from(format!(
            "  Min score:        {:.2}",
            config.safety.min_score_threshold
        )),
        Line::from(format!(
            "  Auto-submit:      {}",
            config.safety.auto_submit
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Build Roadmap Status",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from("  [x] Goal 1: Core, LLM + Faux, SQLite, Profile & Evidence"),
        Line::from("  [ ] Goal 2: Sources (YC/HN/ATS), Scoring, Dossier, Telegram Digest"),
        Line::from("  [ ] Goal 3: Drafting, Approval Gate, Gmail Send, Follow-ups"),
        Line::from("  [ ] Goal 4: Browser Auto-Apply (Greenhouse, Lever, Ashby)"),
        Line::from("  [ ] Goal 5: Plugin API Freeze & MCP Support"),
    ];

    let left = Paragraph::new(overview_lines)
        .block(Block::default().borders(Borders::ALL).title(" Overview "))
        .wrap(Wrap { trim: false });
    f.render_widget(left, cols[0]);

    let opp_rows: Vec<Row> = state
        .opportunities
        .iter()
        .map(|o| {
            Row::new(vec![
                Cell::from(o.stage.clone()),
                Cell::from(o.company.clone()),
                Cell::from(o.title.clone()),
                Cell::from(
                    o.score
                        .map(|s| format!("{:.2}", s))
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
            "Scoring LLM (cheap/fast filter)",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Provider:  {}", config.scoring_llm.provider)),
        Line::from(format!("  Model:     {}", config.scoring_llm.model)),
        Line::from(format!(
            "  Base URL:  {}",
            config.scoring_llm.base_url.as_deref().unwrap_or("(default)")
        )),
        Line::from(format!(
            "  API Key:   {}",
            mask_secret(config.scoring_llm.api_key.as_deref())
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Drafting LLM (strong writer)",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Provider:  {}", config.drafting_llm.provider)),
        Line::from(format!("  Model:     {}", config.drafting_llm.model)),
        Line::from(format!(
            "  Base URL:  {}",
            config.drafting_llm.base_url.as_deref().unwrap_or("(default)")
        )),
        Line::from(format!(
            "  API Key:   {}",
            mask_secret(config.drafting_llm.api_key.as_deref())
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Embedding LLM",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Provider:  {}", config.embedding_llm.provider)),
        Line::from(format!("  Model:     {}", config.embedding_llm.model)),
        Line::from(format!(
            "  API Key:   {}",
            mask_secret(config.embedding_llm.api_key.as_deref())
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Telegram Channel",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Enabled:   {}", config.telegram.enabled)),
        Line::from(format!(
            "  Bot Token: {}",
            mask_secret(config.telegram.bot_token.as_deref())
        )),
        Line::from(format!(
            "  Chat ID:   {}",
            config
                .telegram
                .chat_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "(not set)".to_string())
        )),
        Line::from(""),
        Line::from(format!("Database:    {}", config.database_path)),
        Line::from(format!("Config Path: {}", AppConfig::config_path().display())),
    ];

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" BYO API Keys & Integrations "),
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
            Constraint::Length(18),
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
