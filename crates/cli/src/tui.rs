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

use get_hired_core::profile::{CredentialKind, Experience, UserProfile};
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

use crate::config::AppConfig;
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

#[derive(Clone, Copy)]
struct DocumentViewport {
    last_offset: usize,
    page_step: usize,
}

struct TuiState {
    active_tab: Tab,
    scroll: usize,
    show_evidence: bool,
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
            show_evidence: false,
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
                let show_evidence = self.show_evidence;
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
                self.show_evidence = show_evidence;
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

    fn navigate(&mut self, tab: Tab) {
        self.active_tab = tab;
        self.scroll = 0;
        self.status_msg.clear();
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
    run_dashboard(config, db, faux, true).await
}

pub(crate) async fn run_dashboard(
    config: &AppConfig,
    db: &Database,
    faux: bool,
    own_screen: bool,
) -> Result<()> {
    let mut state = TuiState::load(db).await?;
    let mut review_config = config.clone();
    review_config.mcp.enabled = false;
    let (pipeline, _) = runtime::build_pipeline(&review_config, db, faux, None).await?;

    enable_raw_mode()?;
    let _screen = RestoreScreen(own_screen);
    let mut stdout = io::stdout();
    if own_screen {
        execute!(stdout, EnterAlternateScreen)?;
    }
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    let result = event_loop(&mut terminal, config, db, &pipeline, &mut state, faux).await;
    if !own_screen {
        terminal.clear()?;
        execute!(terminal.backend_mut(), crossterm::cursor::MoveTo(0, 0))?;
    }
    if own_screen
        && result
            .as_ref()
            .is_err_and(|error| error.is::<crate::terminal_ui::Interrupted>())
    {
        return Ok(());
    }
    result
}

struct RestoreScreen(bool);

impl Drop for RestoreScreen {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        if self.0 {
            let _ = execute!(io::stdout(), LeaveAlternateScreen);
        }
        let _ = execute!(io::stdout(), crossterm::cursor::Show);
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
        let mut document_viewport = None;
        terminal.draw(|f| {
            document_viewport = draw_ui(f, config, state, faux);
            if let Some(palette) = &palette {
                draw_palette(f, palette);
            }
        })?;
        if let Some(viewport) = document_viewport {
            state.scroll = state.scroll.min(viewport.last_offset);
        }
        let document_scroll_limit = document_viewport.map(|viewport| viewport.last_offset);
        let page_step = document_viewport.map_or(4, |viewport| viewport.page_step);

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
                    return Err(crate::terminal_ui::Interrupted.into());
                }
                if let Some(menu) = palette.as_mut() {
                    match key.code {
                        KeyCode::Esc => palette = None,
                        KeyCode::Enter => {
                            if let Some(tab) = menu.matches().get(menu.selected) {
                                state.navigate(*tab);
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
                    KeyCode::Tab | KeyCode::Right => state.navigate(state.active_tab.next()),
                    KeyCode::BackTab | KeyCode::Left => state.navigate(state.active_tab.prev()),
                    KeyCode::Char(digit @ '1'..='7') => {
                        state.navigate(Tab::ALL[(digit as u8 - b'1') as usize]);
                    }
                    KeyCode::PageDown => {
                        state.scroll = state.scroll.saturating_add(page_step).min(
                            document_scroll_limit.unwrap_or_else(|| {
                                state.audit.len().max(state.evidence.len()).max(32)
                            }),
                        )
                    }
                    KeyCode::PageUp => state.scroll = state.scroll.saturating_sub(page_step),
                    KeyCode::Home if document_scroll_limit.is_some() => state.scroll = 0,
                    KeyCode::End if document_scroll_limit.is_some() => {
                        state.scroll = document_scroll_limit.unwrap_or_default()
                    }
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
                            state.scroll = state.scroll.saturating_add(1).min(
                                document_scroll_limit
                                    .unwrap_or_else(|| state.audit.len().max(state.evidence.len())),
                            )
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
                    KeyCode::Char('e') if state.active_tab == Tab::ProfileEvidence => {
                        state.show_evidence = !state.show_evidence;
                        state.scroll = 0;
                        state.status_msg.clear();
                    }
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

fn draw_ui(
    f: &mut Frame,
    config: &AppConfig,
    state: &TuiState,
    faux: bool,
) -> Option<DocumentViewport> {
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
        return None;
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

    let mut document_viewport = None;
    match state.active_tab {
        Tab::Dashboard => draw_dashboard(f, content, state),
        Tab::Opportunities => draw_opportunities(f, content, state),
        Tab::DraftsTracking => draw_drafts_tracking(f, content, state),
        Tab::Applications => draw_applications(f, content, state),
        Tab::ProfileEvidence => document_viewport = Some(draw_profile(f, content, state)),
        Tab::ConfigKeys => {
            document_viewport = Some(draw_document(
                f,
                content,
                " Integrations ",
                integration_lines(config),
                state.scroll,
            ));
        }
        Tab::AuditLog => draw_audit_log(f, content, state),
    }
    let actions = match state.active_tab {
        Tab::DraftsTracking => "↑↓ select  PgUp/PgDn read  a approve  x skip",
        Tab::Applications => "↑↓ select  PgUp/PgDn read  a approve  x skip  c complete",
        Tab::Opportunities => "↑↓ select  PgUp/PgDn read details",
        Tab::ProfileEvidence if state.show_evidence => "↑↓ scroll  PgUp/PgDn page  e overview",
        Tab::ProfileEvidence => "↑↓ scroll  PgUp/PgDn page  e evidence",
        Tab::ConfigKeys => "↑↓ scroll  Esc close dashboard",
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
        " Tab switch view  / or Ctrl+P views  Esc close dashboard "
    } else {
        " Tab views  / find  Esc close "
    };
    f.render_widget(
        Paragraph::new(navigation).style(Style::default().fg(SIGNAL).bg(PANEL)),
        footer,
    );
    document_viewport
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

fn draw_profile(f: &mut Frame, area: Rect, state: &TuiState) -> DocumentViewport {
    let [tabs, document] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(area);
    let selected = Style::default()
        .fg(SIGNAL)
        .bg(SELECTION)
        .add_modifier(Modifier::BOLD);
    let inactive = Style::default().fg(MUTED);
    let overview_style = if state.show_evidence {
        inactive
    } else {
        selected
    };
    let evidence_style = if state.show_evidence {
        selected
    } else {
        inactive
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Overview ", overview_style),
            Span::raw(" "),
            Span::styled(
                format!(" Evidence ({}) ", state.evidence.len()),
                evidence_style,
            ),
        ])),
        tabs,
    );
    let (title, lines) = if state.show_evidence {
        (" Evidence ", evidence_lines(&state.evidence))
    } else {
        (" Profile ", profile_lines(state.profile.as_ref()))
    };
    draw_document(f, document, title, lines, state.scroll)
}

pub(crate) fn profile_lines(profile: Option<&UserProfile>) -> Vec<Line<'static>> {
    let Some(profile) = profile else {
        return vec![Line::raw(
            "No profile set up yet. Use /profile setup in chat.",
        )];
    };
    let mut lines = vec![Line::styled(
        profile.name.clone(),
        Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
    )];
    let description = profile
        .headline
        .iter()
        .chain(&profile.location)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ");
    if !description.is_empty() {
        lines.push(Line::styled(description, Style::default().fg(MUTED)));
    }
    if let Some(summary) = &profile.summary {
        push_prose(&mut lines, summary, Style::default());
    }

    append_roles(&mut lines, "Work experience", &profile.experiences);
    if !profile.projects.is_empty() {
        section(&mut lines, "Projects");
        for project in &profile.projects {
            lines.push(item_title(project.name.clone()));
            if !project.tech_stack.is_empty() {
                lines.push(Line::styled(
                    project.tech_stack.join(" · "),
                    Style::default().fg(MUTED),
                ));
            }
            if let Some(description) = &project.description {
                push_prose(&mut lines, description, Style::default());
            }
            append_bullets(&mut lines, &project.highlights);
            lines.extend(
                project
                    .repo
                    .iter()
                    .chain(
                        project
                            .url
                            .iter()
                            .filter(|url| Some(*url) != project.repo.as_ref()),
                    )
                    .map(|url| Line::styled(url.clone(), Style::default().fg(MUTED))),
            );
            lines.push(Line::default());
        }
    }

    if !profile.education.is_empty() {
        section(&mut lines, "Education");
        for education in &profile.education {
            lines.push(item_title(education.institution.clone()));
            let field = (!education.field.is_empty()
                && !education.degree.contains(&education.field))
            .then_some(education.field.as_str());
            let degree = [Some(education.degree.as_str()), field]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            lines.push(Line::raw(degree));
            append_dates(
                &mut lines,
                education.start_date.as_deref(),
                education.end_date.as_deref(),
            );
            if let Some(gpa) = &education.gpa {
                lines.push(Line::raw(format!("GPA {gpa}")));
            }
            lines.push(Line::default());
        }
    }

    append_roles(&mut lines, "Leadership", &profile.leadership);
    if !profile.achievements.is_empty() {
        section(&mut lines, "Achievements");
        for achievement in &profile.achievements {
            lines.push(item_title(achievement.title.clone()));
            if let Some(date) = &achievement.date {
                lines.push(Line::styled(date.clone(), Style::default().fg(MUTED)));
            }
            if let Some(details) = &achievement.details {
                push_prose(&mut lines, details, Style::default());
            }
            if let Some(url) = &achievement.url {
                lines.push(Line::styled(url.clone(), Style::default().fg(MUTED)));
            }
            lines.push(Line::default());
        }
    }

    if !profile.credentials.is_empty() {
        section(&mut lines, "Credentials");
        for credential in &profile.credentials {
            lines.push(item_title(credential.name.clone()));
            let kind = match credential.kind {
                CredentialKind::Certification => "Certification",
                CredentialKind::Course => "Course",
            };
            let detail = [
                Some(kind),
                credential.issuer.as_deref(),
                credential.date.as_deref(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            lines.push(Line::styled(detail, Style::default().fg(MUTED)));
            if let Some(url) = &credential.url {
                lines.push(Line::styled(url.clone(), Style::default().fg(MUTED)));
            }
            lines.push(Line::default());
        }
    }

    if !profile.skills.is_empty() {
        section(&mut lines, "Skills");
        lines.push(Line::raw(profile.skills.join(" · ")));
    }
    lines
}

fn section(lines: &mut Vec<Line<'static>>, name: &'static str) {
    if lines.last().is_some_and(|line| line.width() > 0) {
        lines.push(Line::default());
    }
    lines.push(Line::styled(
        name,
        Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
    ));
}

fn item_title(title: String) -> Line<'static> {
    Line::styled(
        title,
        Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
    )
}

fn push_prose(lines: &mut Vec<Line<'static>>, text: &str, style: Style) {
    lines.extend(
        text.lines()
            .map(|line| Line::styled(line.to_owned(), style)),
    );
}

fn append_bullets(lines: &mut Vec<Line<'static>>, bullets: &[String]) {
    for bullet in bullets {
        if let Some((first, rest)) = bullet.split_once('\n') {
            lines.push(Line::raw(format!("• {first}")));
            push_prose(lines, rest, Style::default());
        } else {
            lines.push(Line::raw(format!("• {bullet}")));
        }
    }
}

fn append_dates(lines: &mut Vec<Line<'static>>, start: Option<&str>, end: Option<&str>) {
    let dates = [start, end]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" – ");
    if !dates.is_empty() {
        lines.push(Line::styled(dates, Style::default().fg(MUTED)));
    }
}

fn append_roles(lines: &mut Vec<Line<'static>>, name: &'static str, roles: &[Experience]) {
    if roles.is_empty() {
        return;
    }
    section(lines, name);
    for role in roles {
        let title = if role.company.trim().is_empty() {
            role.title.clone()
        } else {
            format!("{} · {}", role.title, role.company)
        };
        lines.push(item_title(title));
        append_dates(lines, role.start_date.as_deref(), role.end_date.as_deref());
        if let Some(description) = &role.description {
            push_prose(lines, description, Style::default());
        }
        append_bullets(lines, &role.highlights);
        lines.push(Line::default());
    }
}

fn evidence_lines(entries: &[EvidenceRow]) -> Vec<Line<'static>> {
    if entries.is_empty() {
        return vec![Line::raw("Evidence appears here after profile import.")];
    }
    let mut lines = Vec::new();
    for entry in entries {
        let category = match entry.category.as_str() {
            "experience" => "Work experience",
            "achievement" => "Achievement",
            "project" => "Project",
            "open_source" => "Open source",
            "skill" => "Skill",
            "education" => "Education",
            "credential" => "Credential",
            "leadership" => "Leadership",
            "publication" => "Publication",
            custom => custom.strip_prefix("custom:").unwrap_or(custom),
        };
        lines.push(Line::styled(
            format!("{category} · {}", entry.source),
            Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
        ));
        push_prose(&mut lines, &entry.claim, Style::default());
        if let Some(details) = &entry.details {
            push_prose(&mut lines, details, Style::default().fg(MUTED));
        }
        lines.push(Line::default());
    }
    lines
}

fn integration_lines(config: &AppConfig) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let telegram_configured = config
        .telegram
        .bot_token
        .as_deref()
        .is_some_and(|token| !token.trim().is_empty());
    let telegram = match (
        telegram_configured,
        config.telegram.enabled,
        config.telegram.chat_id,
    ) {
        (true, true, Some(_)) => "Linked",
        (true, _, _) | (_, true, _) => "Setup incomplete or disabled",
        _ => "Not linked",
    };
    section(&mut lines, "Telegram");
    lines.push(Line::raw(telegram));
    lines.push(Line::raw("In chat, run /connect and select Telegram."));

    section(&mut lines, "MCP");
    let active_servers = config
        .mcp
        .servers
        .iter()
        .filter(|server| server.enabled)
        .count();
    let mcp = if config.mcp.enabled {
        format!(
            "{active_servers} enabled · {} configured",
            config.mcp.servers.len()
        )
    } else {
        format!("Disabled · {} configured", config.mcp.servers.len())
    };
    lines.push(Line::raw(mcp));
    lines.push(Line::raw("In chat, run /mcp to manage servers."));

    section(&mut lines, "Models");
    for (role, model) in [
        ("Scoring", &config.scoring_llm),
        ("Drafting", &config.drafting_llm),
        ("Embedding", &config.embedding_llm),
    ] {
        lines.push(Line::raw(format!(
            "{role} · {} / {}",
            model.provider, model.model
        )));
    }
    lines.push(Line::raw("In chat, run /model to choose a model."));

    section(&mut lines, "Gmail");
    let gmail = if config.gmail.enabled
        && config.gmail.sender_email.is_some()
        && config.gmail.refresh_token.is_some()
    {
        "Linked"
    } else if config.gmail.enabled || config.gmail.client_id.is_some() {
        "Setup incomplete or disabled"
    } else {
        "Not linked"
    };
    lines.push(Line::raw(gmail));
    lines.push(Line::raw(
        "In chat, run /setup gmail to configure delivery.",
    ));
    lines
}

fn draw_document(
    f: &mut Frame,
    area: Rect,
    title: &'static str,
    lines: Vec<Line<'static>>,
    scroll: usize,
) -> DocumentViewport {
    let block = surface(title);
    let mut bounds = block.inner(area);
    bounds.width = bounds.width.min(96);
    let mut lines = wrap_document(lines, usize::from(bounds.width));
    while lines.last().is_some_and(|line| line.width() == 0) {
        lines.pop();
    }
    let rows = usize::from(bounds.height);
    let last_offset = lines.len().saturating_sub(rows);
    let lines: Vec<_> = lines
        .into_iter()
        .skip(scroll.min(last_offset))
        .take(rows)
        .collect();
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(lines), bounds);
    DocumentViewport {
        last_offset,
        page_step: rows.saturating_sub(1).max(1),
    }
}

/// Wrap on word boundaries, splitting long URLs by terminal cells so every row can be scrolled.
fn wrap_document(lines: Vec<Line<'static>>, width: usize) -> Vec<Line<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut wrapped = Vec::new();
    for line in lines {
        if line.width() <= width {
            wrapped.push(line);
            continue;
        }

        let mut buffer = String::new();
        let mut used = 0;
        for word in line.to_string().split_whitespace() {
            let word = Span::raw(word);
            if !buffer.is_empty() && used + 1 + word.width() > width {
                wrapped.push(Line::styled(std::mem::take(&mut buffer), line.style));
                used = 0;
            }
            if !buffer.is_empty() {
                buffer.push(' ');
                used += 1;
            }
            if word.width() <= width {
                buffer.push_str(&word.content);
                used += word.width();
                continue;
            }
            for grapheme in word.styled_graphemes(line.style) {
                let cell_width = Span::raw(grapheme.symbol).width();
                if !buffer.is_empty() && used + cell_width > width {
                    wrapped.push(Line::styled(std::mem::take(&mut buffer), line.style));
                    used = 0;
                }
                buffer.push_str(grapheme.symbol);
                used += cell_width;
            }
        }
        if !buffer.is_empty() {
            wrapped.push(Line::styled(buffer, line.style));
        }
    }
    wrapped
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_keeps_role_details_separate_from_awards() {
        let profile: UserProfile = serde_json::from_value(serde_json::json!({
            "name": "Asha Rao",
            "email": "private@example.com",
            "experiences": [{
                "title": "Research Engineer",
                "company": "Sample Lab",
                "start_date": "2024",
                "highlights": ["Built a benchmark."]
            }],
            "achievements": [{ "title": "Research prize" }],
            "credentials": [{ "name": "Programming", "kind": "course" }]
        }))
        .unwrap();
        let lines: Vec<_> = profile_lines(Some(&profile))
            .iter()
            .map(ToString::to_string)
            .collect();
        let text = lines.join("\n");
        assert!(text.contains(
            "Work experience\nResearch Engineer · Sample Lab\n2024\n• Built a benchmark."
        ));
        assert!(text.contains("Achievements\nResearch prize"));
        assert!(text.contains("Credentials\nProgramming\nCourse"));
        assert!(!text.contains("private@example.com"));
    }

    #[test]
    fn evidence_shows_role_bullets_and_wraps_long_links() {
        const LINK: &str = "https://example.com/研究者/説明/rust";
        let entries = [EvidenceRow {
            id: "evidence-id".into(),
            category: "experience".into(),
            claim: "Built a benchmark.".into(),
            source: "resume:Sample Lab".into(),
            details: Some(LINK.into()),
            embedding: None,
            created_at: "2025-01-01".into(),
        }];
        let mut lines = evidence_lines(&entries).into_iter();
        assert_eq!(
            lines.next().unwrap().to_string(),
            "Work experience · resume:Sample Lab"
        );
        assert_eq!(lines.next().unwrap().to_string(), "Built a benchmark.");

        let wrapped = wrap_document(vec![lines.next().unwrap()], 12);
        assert!(wrapped.iter().all(|line| line.width() <= 12));
        assert_eq!(
            wrapped.iter().map(ToString::to_string).collect::<String>(),
            LINK
        );
    }

    #[test]
    fn document_scroll_stops_at_the_last_visible_page() {
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(24, 5)).unwrap();
        terminal
            .draw(|frame| {
                let lines = (1..=8)
                    .map(|number| Line::raw(format!("Record {number}")))
                    .chain([Line::default()])
                    .collect();
                let view = draw_document(frame, frame.area(), " Profile ", lines, usize::MAX);
                assert_eq!(view.last_offset, 4);
                assert_eq!(view.page_step, 3);
            })
            .unwrap();
        let rendered: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(rendered.contains("Record 5"));
        assert!(rendered.contains("Record 8"));
        assert!(!rendered.contains("Record 4"));
    }

    #[test]
    fn integrations_show_next_actions_without_token_fragments() {
        let mut config = AppConfig::default();
        config.telegram.enabled = true;
        config.telegram.bot_token = Some("tgtoken12345".into());
        config.telegram.chat_id = Some(12345678);
        config.drafting_llm.api_key = Some("llmkey12345".into());
        let text = integration_lines(&config)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("Telegram\nLinked\nIn chat, run /connect and select Telegram."));
        assert!(text.contains("/mcp"));
        assert!(!text.contains("tgto"));
        assert!(!text.contains("llmk"));
        assert!(!text.contains("12345678"));
    }
}
