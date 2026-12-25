//! Interactive Terminal UI (TUI) dashboard using ratatui + crossterm.
//!
//! Provides live inspection of workspace status, discovered/scored/researched
//! opportunities with dossier hooks, outreach drafts + reply/follow-up tracking
//! (with interactive Approve `[a]` and Skip `[x]` via `ApprovalGate`), profile &
//! evidence bank, BYO LLM / Telegram / Gmail OAuth2 settings, and audit log.

mod review;
use review::{confirmation, draw_reviews, Decision};

use std::io;
use std::sync::Arc;

use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, Wrap};
use ratatui::{Frame, Terminal};

use get_hired_core::profile::{CredentialKind, Experience, UserProfile};
use get_hired_core::types::{Contact, Dossier};
use get_hired_pipeline::Pipeline;
use get_hired_store::models::{AuditLogRow, EvidenceRow, OpportunityRow};
use get_hired_store::repos::{
    ApplicationReview, AuditRepo, ContactRepo, DossierRepo, DraftReview, EvidenceRepo,
    LearningRepo, OpportunityRepo, ProfileRepo, ReviewCounts, ReviewRepo,
};
use get_hired_store::Database;

use crate::config::AppConfig;
use crate::runtime;
use crate::terminal_ui::{surface, INK, MUTED, PANEL, SELECTION, SIGNAL, TEXT};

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
    matches_only: bool,
    min_score: f64,
    selected_draft: usize,
    selected_app: usize,
    paused: bool,
    profile: Option<UserProfile>,
    evidence: Vec<EvidenceRow>,
    opportunities: Vec<OpportunityRow>,
    selected_detail: Option<OpportunityDetail>,
    drafts: Vec<DraftReview>,
    applications: Vec<ApplicationReview>,
    counts: ReviewCounts,
    opportunity_count: i64,
    audit: Vec<AuditLogRow>,
    status_msg: String,
}

fn retained_index<T>(old: &[T], new: &[T], index: usize, id: impl Fn(&T) -> &str) -> usize {
    old.get(index)
        .and_then(|old| new.iter().position(|row| id(row) == id(old)))
        .unwrap_or(0)
}

async fn load_roles(
    db: &Database,
    min_score: f64,
    matches_only: bool,
) -> Result<Vec<OpportunityRow>> {
    Ok(if matches_only {
        OpportunityRepo::top_for_digest(db.pool(), min_score, 50).await?
    } else {
        OpportunityRepo::recent(db.pool(), 50).await?
    })
}

impl TuiState {
    async fn load(db: &Database, min_score: f64, matches_only: bool) -> Result<Self> {
        let profile = ProfileRepo::load(db.pool()).await?;
        let evidence = EvidenceRepo::all(db.pool()).await?;
        let opportunities = load_roles(db, min_score, matches_only).await?;
        let drafts = ReviewRepo::drafts(db.pool(), 50).await?;
        let applications = ReviewRepo::applications(db.pool(), 50).await?;
        let counts = ReviewRepo::counts(db.pool()).await?;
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
            matches_only,
            min_score,
            selected_draft: 0,
            selected_app: 0,
            paused,
            profile,
            evidence,
            opportunities,
            selected_detail,
            drafts,
            applications,
            counts,
            opportunity_count,
            audit,
            status_msg: String::new(),
        })
    }

    async fn refresh(&mut self, db: &Database) -> bool {
        match Self::load(db, self.min_score, self.matches_only).await {
            Ok(fresh) => {
                let tab = self.active_tab;
                let show_evidence = self.show_evidence;
                let sel_opp = retained_index(
                    &self.opportunities,
                    &fresh.opportunities,
                    self.selected_opp,
                    |item| &item.id,
                );
                let sel_draft =
                    retained_index(&self.drafts, &fresh.drafts, self.selected_draft, |item| {
                        &item.draft.id
                    });
                let sel_app = retained_index(
                    &self.applications,
                    &fresh.applications,
                    self.selected_app,
                    |item| &item.application.id,
                );
                *self = fresh;
                self.active_tab = tab;
                self.show_evidence = show_evidence;
                self.selected_opp = sel_opp;
                self.selected_draft = sel_draft;
                self.selected_app = sel_app;
                if let Some(opp) = self.opportunities.get(self.selected_opp) {
                    self.selected_detail = Some(load_detail(db, &opp.id).await);
                }
                self.status_msg = "Refreshed".to_string();
                true
            }
            Err(e) => {
                self.status_msg = format!("Refresh error: {}", e);
                false
            }
        }
    }

    async fn toggle_matches(&mut self, db: &Database) {
        let result = load_roles(db, self.min_score, !self.matches_only).await;
        match result {
            Ok(items) => {
                self.matches_only = !self.matches_only;
                self.opportunities = items;
                self.selected_opp = 0;
                self.scroll = 0;
                self.selected_detail = if let Some(opp) = self.opportunities.first() {
                    Some(load_detail(db, &opp.id).await)
                } else {
                    None
                };
            }
            Err(error) => self.status_msg = format!("Could not load roles: {error}"),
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
    anyhow::ensure!(
        crate::terminal_ui::is_interactive(),
        "Dashboard needs an interactive terminal. Use get-hired status for plain text."
    );
    let faux = faux || config.offline_demo();
    let mut state = TuiState::load(db, config.safety.min_score_threshold, false).await?;
    let mut review_config = config.clone();
    review_config.mcp.enabled = false;
    let (pipeline, _) = runtime::build_pipeline(&review_config, db, faux, None).await?;

    enable_raw_mode()?;
    let _screen = RestoreScreen(own_screen);
    let mut stdout = io::stdout();
    if own_screen {
        execute!(stdout, EnterAlternateScreen)?;
    }
    execute!(stdout, EnableBracketedPaste)?;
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
        let _ = execute!(io::stdout(), DisableBracketedPaste);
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

fn too_small(area: Rect) -> bool {
    area.width < 36 || area.height < 12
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
    let mut pending: Option<Decision> = None;
    let monochrome = std::env::var_os("NO_COLOR").is_some();
    loop {
        let mut document_viewport = None;
        let mut small = false;
        let mut can_confirm = false;
        terminal.draw(|f| {
            small = too_small(f.area());
            if small {
                pending = None;
                palette = None;
            }
            if let Some(decision) = pending {
                can_confirm = draw_confirmation(f, state, decision, config.effective_dry_run(faux));
            } else {
                document_viewport = draw_ui(f, config, state, faux);
                if let Some(palette) = &palette {
                    draw_palette(f, palette);
                }
            }
            if monochrome {
                for cell in &mut f.buffer_mut().content {
                    cell.fg = Color::Reset;
                    cell.bg = Color::Reset;
                }
            }
        })?;
        if let Some(viewport) = document_viewport {
            state.scroll = state.scroll.min(viewport.last_offset);
        }
        let document_scroll_limit = document_viewport.map_or(0, |viewport| viewport.last_offset);
        let page_step = document_viewport.map_or(4, |viewport| viewport.page_step);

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
            if small {
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
                    return Ok(());
                }
                continue;
            }
            if let Some(decision) = pending {
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('n' | 'q')) {
                    pending = None;
                } else if can_confirm && key.code == KeyCode::Char('y') && key.modifiers.is_empty()
                {
                    pending = None;
                    match state.decide(pipeline, decision).await {
                        Ok(message) => {
                            if state.refresh(db).await {
                                state.status_msg = message;
                            } else {
                                state.status_msg = format!("{message} · Refresh failed, press r");
                            }
                        }
                        Err(error) => {
                            state.refresh(db).await;
                            state.status_msg = format!("! {error}");
                        }
                    }
                }
                continue;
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
            state.status_msg.clear();
            if let Some(decision) = state.decision_for(key.code) {
                pending = Some(decision);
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
                    state.scroll = state
                        .scroll
                        .saturating_add(page_step)
                        .min(document_scroll_limit)
                }
                KeyCode::PageUp => state.scroll = state.scroll.saturating_sub(page_step),
                KeyCode::Home => state.scroll = 0,
                KeyCode::End => state.scroll = document_scroll_limit,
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
                    _ => state.scroll = state.scroll.saturating_add(1).min(document_scroll_limit),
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
                KeyCode::Char('m') if state.active_tab == Tab::Opportunities => {
                    state.toggle_matches(db).await;
                }
                KeyCode::Char('e') if state.active_tab == Tab::ProfileEvidence => {
                    state.show_evidence = !state.show_evidence;
                    state.scroll = 0;
                    state.status_msg.clear();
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
    if too_small(area) {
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
    } else if config.effective_dry_run(faux) {
        "DRY RUN"
    } else if header.width < 40 {
        "LIVE"
    } else {
        "LIVE · APPROVAL REQUIRED"
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                "Get Hired",
                Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  ·  {mode}"), Style::default().fg(MUTED)),
        ])),
        header,
    );
    if header.height >= 2 {
        let mut tabs = Vec::new();
        for tab in Tab::ALL {
            let active = tab == state.active_tab;
            let label = if header.width >= 95 || (header.width < 65 && active) {
                tab.title()
            } else if header.width >= 65 {
                [
                    "Home", "Roles", "Drafts", "Forms", "Profile", "Links", "Audit",
                ][tab.index()]
            } else {
                ""
            };
            let style = if active {
                Style::default()
                    .bg(SELECTION)
                    .fg(SIGNAL)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                Style::default().fg(MUTED)
            };
            let label = if label.is_empty() {
                String::new()
            } else {
                format!(" {label}")
            };
            tabs.push(Span::styled(format!("{}{label} ", tab.index() + 1), style));
            if header.width >= 65 {
                tabs.push(Span::raw(" "));
            }
        }
        f.render_widget(
            Paragraph::new(Line::from(tabs)),
            Rect::new(header.x, header.y + 1, header.width, 1),
        );
    }

    let mut document_viewport = None;
    match state.active_tab {
        Tab::Dashboard => draw_dashboard(f, content, state),
        Tab::Opportunities => document_viewport = Some(draw_opportunities(f, content, state)),
        Tab::DraftsTracking | Tab::Applications => {
            document_viewport = Some(draw_reviews(f, content, state))
        }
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
        Tab::AuditLog => document_viewport = Some(draw_audit_log(f, content, state)),
    }
    let actions = match state.active_tab {
        Tab::DraftsTracking | Tab::Applications => match state.decisions() {
            [Decision::Approve, ..] if status.width < 48 => "↑↓  PgDn  a approve  x skip",
            [Decision::Complete, ..] if status.width < 48 => "↑↓  PgDn  c complete  x skip",
            [Decision::Approve, ..] => "↑↓ select  PgUp/PgDn read  a approve  x skip",
            [Decision::Complete, ..] => "↑↓ select  PgUp/PgDn read  c complete  x skip",
            [Decision::Skip] => "↑↓ select  PgDn read  x skip",
            _ => "↑↓ select  PgUp/PgDn read",
        },
        Tab::Opportunities if state.matches_only => "↑↓ select  m recent  PgDn read",
        Tab::Opportunities if status.width < 48 => "↑↓ select  m matches  PgDn read",
        Tab::Opportunities => "↑↓ select  m best matches  PgUp/PgDn read",
        Tab::AuditLog => "↑↓ scroll  PgUp/PgDn page",
        Tab::ProfileEvidence if status.width < 40 && state.show_evidence => "↑↓ scroll  e overview",
        Tab::ProfileEvidence if status.width < 40 => "↑↓ scroll  e evidence",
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
        " Tab switch  / views  r refresh  Esc close dashboard "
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
    let counts = &state.counts;
    let attention = counts.filling + counts.failed;
    let accent = Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(MUTED);
    let mut lines = Vec::new();
    if state.paused {
        lines.push(Line::styled("Background work paused", accent));
    }
    let wide = area.width >= 54 && area.height >= 16;
    if wide {
        let name = state.profile.as_ref().map_or("No profile", |p| &p.name);
        lines.push(item_title(format!(
            "{name}  ·  {} evidence entries",
            state.evidence.len()
        )));
        lines.push(Line::default());
    }
    let next = if counts.pending > 0 {
        "4  Check forms before submission"
    } else if attention > 0 {
        "4  Resolve application issues"
    } else if counts.drafts > 0 {
        "3  Review outreach"
    } else if state.profile.is_none() {
        "In chat, run /profile setup"
    } else if state.opportunity_count == 0 {
        "In chat, run /search"
    } else {
        "2  Compare roles · m for matches"
    };
    lines.push(Line::styled("Next step", accent));
    lines.push(item_title(next.to_string()));
    lines.push(Line::default());
    lines.push(Line::raw(format!(
        "2  Roles          {} saved",
        state.opportunity_count
    )));
    lines.push(Line::raw(format!(
        "3  Drafts         {} to review",
        counts.drafts
    )));
    lines.push(Line::raw(format!(
        "4  Applications   {} to review",
        counts.pending
    )));
    if attention > 0 {
        lines.push(Line::styled(
            format!("                  {attention} need input"),
            accent,
        ));
    }
    if wide {
        lines.push(Line::default());
        lines.push(Line::styled("Activity", accent));
        lines.push(Line::raw(format!(
            "{} sent  ·  {} replies  ·  {} follow-ups queued",
            counts.sent, counts.replies, counts.scheduled
        )));
        lines.push(Line::raw(format!(
            "{} applications submitted",
            counts.submitted
        )));
        lines.push(Line::default());
        lines.push(Line::styled(
            "5 Profile     6 Integrations     7 Audit log",
            dim,
        ));
    }
    let width = area.width.min(60);
    let top = area.height.saturating_sub(lines.len() as u16) / 2;
    f.render_widget(
        Paragraph::new(lines),
        Rect::new(
            area.x + (area.width - width) / 2,
            area.y + top,
            width,
            area.height - top,
        ),
    );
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
            format!(
                "{} {:<16} {}",
                if palette.selected == index {
                    "›"
                } else {
                    " "
                },
                tab.command(),
                tab.title()
            ),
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

fn fit(score: Option<f64>) -> String {
    score
        .map(|s| format!("{:.0}%", s * 100.0))
        .unwrap_or_else(|| "—".into())
}

fn draw_opportunities(f: &mut Frame, area: Rect, state: &TuiState) -> DocumentViewport {
    let Some(opp) = state.opportunities.get(state.selected_opp) else {
        let hint = if state.matches_only {
            format!(
                "No scored or researched roles at {:.0}% or above. Press m to see recent roles.",
                state.min_score * 100.0
            )
        } else {
            "Run /search in chat to find and score roles, then press r to refresh.".into()
        };
        return draw_document(f, area, " No roles ", vec![Line::raw(hint)], 0);
    };
    let [list, detail] = Layout::vertical([
        Constraint::Length((area.height / 3).clamp(3, 10)),
        Constraint::Min(1),
    ])
    .areas(area);
    let capacity = usize::from(list.height.saturating_sub(2));
    let first = state
        .selected_opp
        .saturating_sub(capacity.saturating_sub(1));
    let rows = state
        .opportunities
        .iter()
        .enumerate()
        .skip(first)
        .take(capacity)
        .map(|(i, item)| {
            let selected = i == state.selected_opp;
            let mut cells = vec![
                Cell::from(if selected { "›" } else { " " }),
                Cell::from(fit(item.score)),
                Cell::from(item.company.as_str()),
                Cell::from(item.title.as_str()),
            ];
            if list.width >= 64 {
                cells.push(Cell::from(item.stage.as_str()));
            }
            let row = Row::new(cells);
            if selected {
                row.style(
                    Style::default()
                        .bg(SELECTION)
                        .fg(TEXT)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                row
            }
        });
    let mut widths = vec![
        Constraint::Length(1),
        Constraint::Length(5),
        Constraint::Fill(2),
        Constraint::Fill(4),
    ];
    let mut header = vec!["", "Fit", "Company", "Role"];
    if list.width >= 64 {
        widths.push(Constraint::Length(16));
        header.push("Stage");
    }
    let view = if state.matches_only {
        "Best matches"
    } else {
        "Recent roles"
    };
    f.render_widget(
        Table::new(rows, widths)
            .header(Row::new(header).style(Style::default().fg(MUTED)))
            .block(surface(format!(
                " {view} · {} of {} ",
                state.selected_opp + 1,
                state.opportunities.len()
            ))),
        list,
    );
    let location = opp.location.as_deref().unwrap_or("Location unspecified");
    let remote = match opp.remote {
        Some(true) => " · Remote",
        Some(false) => " · On-site or hybrid",
        None => "",
    };
    let mut lines = vec![
        item_title(format!("{} · {}", opp.company, opp.title)),
        Line::raw(format!(
            "{location}{remote} · {} · {}",
            opp.source, opp.stage
        )),
        Line::styled(
            format!("Fit  {}", fit(opp.score)),
            Style::default().fg(SIGNAL),
        ),
    ];
    if let Some(ref reasons_raw) = opp.score_reasons {
        if let Ok(reasons) = serde_json::from_str::<Vec<String>>(reasons_raw) {
            if !reasons.is_empty() {
                append_bullets(&mut lines, &reasons);
            }
        }
    }

    if let Some(url) = &opp.url {
        lines.push(Line::raw(url.clone()));
    }
    lines.push(Line::styled(
        format!("Role ID · {}", opp.id),
        Style::default().fg(MUTED),
    ));
    if let Some(ref det) = state.selected_detail {
        if let Some(ref dossier) = det.dossier {
            if let Some(ref sum) = dossier.company_summary {
                lines.push(Line::from(format!("Summary: {}", sum)));
            }
            if let Some(ref hook) = dossier.hook {
                lines.push(Line::from(Span::styled(
                    format!("Outreach Hook: {}", hook),
                    Style::default().fg(SIGNAL),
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
    if let Some(description) = &opp.description {
        section(&mut lines, "Job description");
        push_prose(&mut lines, description, Style::default());
    }
    draw_document(f, detail, " Role details ", lines, state.scroll)
}

fn draw_confirmation(f: &mut Frame, state: &TuiState, decision: Decision, dry_run: bool) -> bool {
    let area = f.area();
    f.render_widget(
        Block::default().style(Style::default().bg(INK).fg(TEXT)),
        area,
    );
    let mode = if dry_run { "DRY RUN" } else { "LIVE" };
    let [content, keys] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area.inner(Margin {
            horizontal: 2,
            vertical: 1,
        }));
    let lines = confirmation(state, decision, dry_run);
    let visible =
        draw_document(f, content, format!(" Confirm · {mode} "), lines, 0).last_offset == 0;
    let hint = if visible {
        " y confirm    n / Esc cancel "
    } else {
        " Enlarge window or Esc to cancel "
    };
    f.render_widget(
        Paragraph::new(hint).style(
            Style::default()
                .bg(PANEL)
                .fg(SIGNAL)
                .add_modifier(Modifier::BOLD),
        ),
        keys,
    );
    visible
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
    title: impl Into<Line<'static>>,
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
    if last_offset > 0 && area.width >= 36 {
        let indicator = format!(
            " {}–{} / {} ",
            scroll.min(last_offset) + 1,
            scroll.min(last_offset) + rows,
            lines.len()
        );
        let block =
            block.title(Line::styled(indicator, Style::default().fg(MUTED)).right_aligned());
        f.render_widget(block, area);
    } else {
        f.render_widget(block, area);
    }
    let lines: Vec<_> = lines
        .into_iter()
        .skip(scroll.min(last_offset))
        .take(rows)
        .collect();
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

fn draw_audit_log(f: &mut Frame, area: Rect, state: &TuiState) -> DocumentViewport {
    let mut lines = Vec::new();
    for entry in &state.audit {
        lines.push(item_title(format!(
            "{} · {}",
            entry.created_at, entry.event_kind
        )));
        if let Some(id) = &entry.opportunity_id {
            lines.push(Line::styled(
                format!("Role ID · {id}"),
                Style::default().fg(MUTED),
            ));
        }
        if let Some(data) = &entry.data {
            push_prose(&mut lines, data, Style::default());
        }
        lines.push(Line::default());
    }
    if lines.is_empty() {
        lines.push(Line::raw("No activity recorded yet."));
    }
    draw_document(f, area, " Recent activity ", lines, state.scroll)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn old_matches_are_ranked_before_limiting_and_stay_selected_on_refresh() {
        use get_hired_core::types::{Opportunity, OpportunityStage, SourceKind};
        let db = Database::in_memory().await.unwrap();
        let mut role = Opportunity::new("Engineer", "Acme", SourceKind::Manual);
        role.stage = OpportunityStage::Scored;
        role.remote = Some(true);
        role.score = Some(0.95);
        role.description = Some(format!(
            "{}Final requirement",
            "Rust rust rust rust rust rust rust rust rust rust\n".repeat(80)
        ));
        OpportunityRepo::insert(db.pool(), &role).await.unwrap();
        for n in 0..51 {
            let other = Opportunity::new(format!("Role {n}"), "Example", SourceKind::Manual);
            OpportunityRepo::insert(db.pool(), &other).await.unwrap();
        }
        let mut state = TuiState::load(&db, 0.75, false).await.unwrap();
        state.navigate(Tab::Opportunities);
        assert_eq!(state.opportunities.len(), 50);
        assert!(state
            .opportunities
            .iter()
            .all(|row| row.id != role.id.to_string()));
        state.toggle_matches(&db).await;
        assert_eq!(state.opportunities.len(), 1);
        let mut better = Opportunity::new("Architect", "Example", SourceKind::Manual);
        better.stage = OpportunityStage::Researched;
        better.score = Some(0.99);
        OpportunityRepo::insert(db.pool(), &better).await.unwrap();
        assert!(state.refresh(&db).await);
        assert_eq!(state.selected_opp, 1);
        assert_eq!(
            state.opportunities[state.selected_opp].id,
            role.id.to_string()
        );

        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        let mut render = |state: &TuiState| {
            terminal
                .draw(|f| {
                    let view = draw_ui(f, &AppConfig::default(), state, false).unwrap();
                    assert!(view.last_offset > 32);
                })
                .unwrap();
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        let first = render(&state);
        assert!(
            first.contains("Best matches") && first.contains("95%") && first.contains("Remote")
        );
        assert!(first.contains(&role.id.to_string()));
        state.scroll = usize::MAX;
        assert!(render(&state).contains("Final requirement"));
        state.toggle_matches(&db).await;
        assert_eq!(state.scroll, 0);
        assert!(!state.matches_only);
    }

    #[tokio::test]
    async fn compact_home_and_resize_warning_keep_navigation_visible() {
        let db = Database::in_memory().await.unwrap();
        let state = TuiState::load(&db, 0.7, false).await.unwrap();
        for (width, height) in [(36, 12), (80, 24), (132, 40), (35, 11)] {
            let mut terminal =
                Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|f| {
                    draw_ui(f, &AppConfig::default(), &state, false);
                })
                .unwrap();
            let rows: Vec<_> = terminal
                .backend()
                .buffer()
                .content()
                .chunks(width as usize)
                .map(|r| {
                    r.iter()
                        .map(|c| c.symbol())
                        .collect::<String>()
                        .trim()
                        .to_owned()
                })
                .filter(|line| !line.is_empty())
                .collect();
            if width == 35 {
                assert_eq!(rows, ["Resize to at least 36 × 12.", "Press q to exit."]);
            } else {
                assert!(rows.iter().any(|s| s == "In chat, run /profile setup"));
                assert!(rows.last().unwrap().contains("Esc close"));
                if width == 36 {
                    assert_eq!(
                        rows,
                        [
                            "Get Hired  ·  DRY RUN",
                            "1 Home 2 3 4 5 6 7",
                            "Next step",
                            "In chat, run /profile setup",
                            "2  Roles          0 saved",
                            "3  Drafts         0 to review",
                            "4  Applications   0 to review",
                            "r refresh  p pause/resume",
                            "Tab views  / find  Esc close"
                        ]
                    );
                }
            }
        }
    }

    #[test]
    fn wrapping_keeps_mixed_script_graphemes_intact() {
        for text in [
            "مهندسبرمجيات",
            "工程師東京",
            "e\u{301}👩‍💻🇮🇳界",
            "Rustالعربية",
        ] {
            let lines = wrap_document(vec![Line::raw(text)], 4);
            assert!(lines.iter().all(|line| line.width() <= 4));
            assert_eq!(
                lines.iter().map(ToString::to_string).collect::<String>(),
                text
            );
        }
    }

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
