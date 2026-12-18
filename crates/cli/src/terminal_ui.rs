//! Shared terminal styling and the native chat composer.
use std::io::{self, IsTerminal, Write};

use anyhow::Result;
use crossterm::{
    cursor::{MoveTo, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
        KeyModifiers,
    },
    execute,
    style::{Attribute, Print, ResetColor, SetAttribute, SetForegroundColor},
    terminal::{
        disable_raw_mode, enable_raw_mode, Clear, ClearType, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
    Terminal, TerminalOptions, Viewport,
};

pub const INK: Color = Color::Rgb(15, 24, 23);
pub const PANEL: Color = Color::Rgb(26, 39, 37);
pub const SELECTION: Color = Color::Rgb(35, 65, 57);
pub const TEXT: Color = Color::Rgb(228, 239, 233);
pub const MUTED: Color = Color::Rgb(155, 178, 168);
pub const SIGNAL: Color = Color::Rgb(139, 235, 191);

pub fn write_setup_heading(out: &mut io::Stdout, title: &str) -> io::Result<()> {
    if out.is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb")
    {
        execute!(
            out,
            SetForegroundColor(crossterm::style::Color::DarkGreen),
            SetAttribute(Attribute::Bold),
            Print(title),
            SetAttribute(Attribute::Reset),
            ResetColor,
        )?;
        writeln!(out)
    } else {
        writeln!(out, "{title}")
    }
}

pub const WORDMARK: [&str; 5] = [
    "█▀▀▀ █▀▀▀ ▀█▀   █  █ ▀█▀ █▀▀▄ █▀▀▀ █▀▀▄",
    "█    █     █    █  █  █  █  █ █    █  █",
    "█ ▀█ █▀▀   █    █▀▀█  █  █▀█  █▀▀  █  █",
    "█  █ █     █    █  █  █  █  ▀ █    █  █",
    "▀▀▀▀ ▀▀▀▀  ▀    ▀  ▀ ▀▀▀ ▀  ▀ ▀▀▀▀ ▀▀▀ ",
];

const COMMANDS: &[(&str, &str)] = &[
    ("/setup", "Choose what to set up"),
    ("/connect", "Connect Gmail or Telegram"),
    ("/links", "Check your connections"),
    ("/unlink", "Disconnect Gmail or Telegram"),
    ("/remote", "Choose when the agent runs"),
    ("/approve", "Approve a reviewed draft or application"),
    ("/skip", "Skip a draft or application"),
    ("/pause", "Pause background work"),
    ("/continue", "Resume background work"),
    ("/mcp", "Manage MCP servers"),
    ("/profile", "View your profile"),
    ("/resume", "Import a résumé"),
    ("/github", "Save your GitHub profile"),
    ("/projects", "List or add projects"),
    ("/status", "See the search queue"),
    ("/search", "Find and score jobs"),
    ("/files", "Control local file access"),
    ("/memory", "Review saved career notes"),
    ("/remember", "Save a career note"),
    ("/dashboard", "Review opportunities and activity"),
    ("/run", "Run the discovery pipeline"),
    ("/drafts", "Review outreach drafts"),
    ("/apply", "Review applications"),
    ("/model", "Choose a model"),
    ("/settings", "Open settings"),
    ("/sources", "View discovery sources"),
    ("/evidence", "Search profile evidence"),
    ("/llm", "Show model assignments"),
    ("/config", "Show a configuration summary"),
    ("/export", "Show shell commands for export"),
    ("/clear", "Start a fresh conversation"),
    ("/help", "Browse all commands"),
    ("/quit", "Close the console"),
    ("/exit", "Close the console"),
];

pub fn print_chat_home(mode: &str, model: &str) -> Result<()> {
    let mut out = io::stdout();
    writeln!(out)?;
    write_setup_heading(&mut out, "Get Hired  /  Career chat")?;
    writeln!(out, "  {model}  ·  {mode}\n")?;
    writeln!(out, "  Ask about your search or type / for commands.\n")?;
    let (_, height) = crossterm::terminal::size()?;
    if height > 14 {
        execute!(out, MoveTo(0, height - 8))?;
    }
    Ok(())
}

pub fn is_interactive() -> bool {
    io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && std::env::var("TERM").as_deref() != Ok("dumb")
}

pub struct SessionScreen;

impl SessionScreen {
    pub fn enter() -> Result<Self> {
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            Clear(ClearType::All),
            MoveTo(0, 0)
        )?;
        Ok(Self)
    }
}

impl Drop for SessionScreen {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            ResetColor,
            LeaveAlternateScreen,
            Show
        );
    }
}

#[derive(Debug)]
pub struct Interrupted;

impl std::fmt::Display for Interrupted {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Terminal session interrupted")
    }
}

impl std::error::Error for Interrupted {}

pub enum WelcomeAction {
    Configure,
    Chat,
    Exit,
}

const MARK: &[&str] = &[
    "##             ########",
    " ###              #####",
    "   ###          ### ###",
    "     ###      ###   ###",
    "   ###      ###",
    " ###      ###",
    "##      ###",
];

pub fn welcome() -> Result<WelcomeAction> {
    use std::time::{Duration, Instant};
    enable_raw_mode()?;
    let raw = RawInput;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let start = Instant::now();
    let animate = std::env::var_os("NO_COLOR").is_none()
        && std::env::var_os("GET_HIRED_REDUCE_MOTION").is_none();
    let mut selected = 0;
    let action = loop {
        let shine = (start.elapsed().as_millis() / 100 % 38) as usize;
        terminal.draw(|frame| {
            let area = frame.area();
            let card = Rect::new(
                area.x + area.width.saturating_sub(70) / 2,
                area.y + area.height.saturating_sub(22) / 3,
                area.width.min(70),
                area.height.min(22),
            );
            let panel = Block::default()
                .title(" Get Hired ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(SELECTION))
                .style(Style::default().fg(TEXT).bg(INK));
            let inside = panel.inner(card);
            frame.render_widget(panel, card);
            let mut rows = Vec::new();
            if inside.height >= 18 {
                rows.extend(MARK.iter().enumerate().map(|(y, row)| {
                    Line::from(
                        row.chars()
                            .enumerate()
                            .map(|(x, ch)| {
                                let tone = if animate && (x + 2 * y).abs_diff(shine) < 3 {
                                    TEXT
                                } else {
                                    SIGNAL
                                };
                                Span::styled(ch.to_string(), Style::default().fg(tone))
                            })
                            .collect::<Vec<_>>(),
                    )
                    .alignment(Alignment::Center)
                }));
                rows.push(Line::default());
            }
            rows.extend([
                Line::styled(
                    "  Set up your career agent",
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Line::default(),
                Line::styled(
                    "  1. Provider and model · choose what powers chat and scoring",
                    Style::default().fg(MUTED),
                ),
                Line::styled(
                    "  2. Profile · import a résumé or enter your experience",
                    Style::default().fg(MUTED),
                ),
                Line::styled(
                    "  3. Delivery mode · choose simulation or approved delivery",
                    Style::default().fg(MUTED),
                ),
                Line::default(),
            ]);
            for (index, label) in ["Start setup", "Open chat and set up later"]
                .into_iter()
                .enumerate()
            {
                let active = index == selected;
                let label = format!("  {} {label}", if active { "›" } else { " " });
                let style = if active {
                    Style::default()
                        .fg(TEXT)
                        .bg(SELECTION)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(MUTED)
                };
                rows.push(Line::styled(label, style));
            }
            if inside.height >= 18 {
                rows.push(Line::default());
            }
            rows.push(Line::styled(
                "  ↑↓ select   Enter confirm   Esc exit",
                Style::default().fg(MUTED),
            ));
            frame.render_widget(Paragraph::new(rows).wrap(Wrap { trim: false }), inside);
        })?;
        if animate && !event::poll(Duration::from_millis(100))? {
            continue;
        }
        if let Event::Key(key) = event::read()? {
            if key.kind == KeyEventKind::Release {
                continue;
            }
            match key.code {
                KeyCode::Up => selected = 0,
                KeyCode::Down => selected = 1,
                KeyCode::Enter if selected == 0 => break WelcomeAction::Configure,
                KeyCode::Enter => break WelcomeAction::Chat,
                KeyCode::Esc => break WelcomeAction::Exit,
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    break WelcomeAction::Exit
                }
                _ => {}
            }
        }
    };
    terminal.clear()?;
    terminal.show_cursor()?;
    execute!(terminal.backend_mut(), MoveTo(0, 0))?;
    drop(raw);
    Ok(action)
}

struct RawInput;

impl Drop for RawInput {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), DisableBracketedPaste);
    }
}

/// Read a single setup field with a hidden-input option and consistent Ctrl+C handling.
pub fn read_field(hidden: bool) -> Result<String> {
    enable_raw_mode()?;
    let _raw = RawInput;
    let mut out = io::stdout();
    execute!(out, EnableBracketedPaste)?;
    let mut input = String::new();
    loop {
        match event::read()? {
            Event::Paste(value) => {
                let value: String = value.chars().filter(|ch| !ch.is_control()).collect();
                if !hidden {
                    execute!(out, Print(&value))?;
                }
                input.push_str(&value);
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                KeyCode::Enter => {
                    execute!(out, Print("\r\n"))?;
                    return Ok(input);
                }
                KeyCode::Esc => anyhow::bail!("Entry cancelled"),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Err(Interrupted.into());
                }
                KeyCode::Backspace => {
                    if let Some(ch) = input.pop().filter(|_| !hidden) {
                        let width = Line::raw(ch.to_string()).width();
                        for _ in 0..width {
                            execute!(out, Print("\x08 \x08"))?;
                        }
                    }
                }
                KeyCode::Char(ch)
                    if !ch.is_control() && !key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    input.push(ch);
                    if !hidden {
                        execute!(out, Print(ch))?;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// Select an item without leaving inline chat scrollback.
pub fn choose(title: &str, choices: &[(&str, &str)], default: usize) -> Result<Option<usize>> {
    if choices.is_empty() {
        return Ok(None);
    }
    enable_raw_mode()?;
    let raw = RawInput;
    let height = crossterm::terminal::size()?
        .1
        .min((choices.len() + 2) as u16);
    let mut terminal = Terminal::with_options(
        CrosstermBackend::new(io::stdout()),
        TerminalOptions {
            viewport: Viewport::Inline(height),
        },
    )?;
    let mut selected = default.min(choices.len() - 1);
    let answer = loop {
        terminal.draw(|frame| {
            let area = frame.area();
            frame.render_widget(
                Paragraph::new(format!("  {title}")).style(Style::default().fg(SIGNAL)),
                Rect::new(area.x, area.y, area.width, area.height.min(1)),
            );
            let count = area.height.saturating_sub(2) as usize;
            let first = selected.saturating_sub(count.saturating_sub(1));
            for (index, (_, label)) in choices.iter().enumerate().skip(first).take(count) {
                let offset = (index - first) as u16 + 1;
                let (prefix, style) = if index == selected {
                    (
                        " › ",
                        Style::default()
                            .fg(TEXT)
                            .bg(SELECTION)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    ("   ", Style::default().fg(MUTED))
                };
                frame.render_widget(
                    Paragraph::new(format!("{prefix}{label}")).style(style),
                    Rect::new(area.x, area.y + offset, area.width, 1),
                );
            }
            if area.height > 1 {
                frame.render_widget(
                    Paragraph::new("  ↑↓ select  ·  Enter confirm  ·  Esc back")
                        .style(Style::default().fg(MUTED)),
                    Rect::new(area.x, area.bottom() - 1, area.width, 1),
                );
            }
        })?;
        if let Event::Key(key) = event::read()? {
            if key.kind == KeyEventKind::Release {
                continue;
            }
            match key.code {
                KeyCode::Up => selected = selected.saturating_sub(1),
                KeyCode::Down => selected = (selected + 1).min(choices.len() - 1),
                KeyCode::Enter => break Ok(Some(selected)),
                KeyCode::Esc => break Ok(None),
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    break Err(Interrupted.into())
                }
                KeyCode::Char(digit) if digit.is_ascii_digit() => {
                    if let Some(index) = choices
                        .iter()
                        .position(|(value, _)| value.starts_with(digit))
                    {
                        break Ok(Some(index));
                    }
                }
                _ => {}
            }
        }
    };
    let origin = terminal.get_frame().area();
    terminal.clear()?;
    terminal.show_cursor()?;
    execute!(terminal.backend_mut(), MoveTo(origin.x, origin.y))?;
    drop(raw);
    answer
}

/// Edit one prompt inline. Command handlers run in cooked mode so their output
/// remains in scrollback and existing setup and hidden-input prompts work.
pub fn read_command(history: &[String]) -> Result<Option<String>> {
    enable_raw_mode()?;
    let raw = RawInput;
    execute!(io::stdout(), EnableBracketedPaste)?;
    let height = crossterm::terminal::size()?.1.min(8);
    let mut terminal = Terminal::with_options(
        CrosstermBackend::new(io::stdout()),
        TerminalOptions {
            viewport: Viewport::Inline(height),
        },
    )?;
    let mut input = Vec::<char>::new();
    let mut cursor = 0;
    let mut history_index = history.len();
    let mut palette = false;
    let mut selected = 0usize;
    let mut origin = Rect::default();

    let submitted = loop {
        let text: String = input.iter().collect();
        let matches: Vec<_> = COMMANDS
            .iter()
            .filter(|(name, _)| !text.starts_with('/') || name.starts_with(&text))
            .collect();
        selected = selected.min(matches.len().saturating_sub(1));
        terminal.draw(|frame| {
            origin = frame.area();
            let area = origin;
            let width = area.width.saturating_sub(4).max(1) as usize;
            let (rows, caret) = wrap_input(&input, cursor, width);
            let composer_height = (rows.len() + 2).clamp(3, 6) as u16;
            let composer_height = composer_height.min(area.height.saturating_sub(1).max(1));
            let composer_y = area
                .bottom()
                .saturating_sub(composer_height + 1)
                .max(area.y);
            let composer = Rect::new(area.x, composer_y, area.width, composer_height);
            let inner_rows = composer_height.saturating_sub(2).max(1) as usize;
            let first = (caret.0 + 1).saturating_sub(inner_rows);
            let padding = u16::from(composer_height >= 3);
            let content = if input.is_empty() {
                vec![Line::styled(
                    " ›  Ask about your search, or type /",
                    Style::default().fg(MUTED),
                )]
            } else {
                rows.iter()
                    .enumerate()
                    .skip(first)
                    .take(inner_rows)
                    .map(|(index, row)| {
                        Line::from(vec![
                            Span::styled(
                                if index == 0 { " ›  " } else { "    " },
                                Style::default().fg(SIGNAL),
                            ),
                            Span::styled(row.clone(), Style::default().fg(TEXT)),
                        ])
                    })
                    .collect()
            };
            frame.render_widget(Block::default().style(Style::default().bg(PANEL)), composer);
            frame.render_widget(
                Paragraph::new(content).style(Style::default().bg(PANEL)),
                Rect::new(area.x, composer_y + padding, area.width, inner_rows as u16),
            );
            if area.width > 4 {
                frame.set_cursor_position((
                    area.x + (4 + caret.1 as u16).min(area.width - 1),
                    composer_y + padding + (caret.0 - first) as u16,
                ));
            }
            if area.height > 1 {
                let help = if palette {
                    " ↑↓ select  ·  Enter run  ·  Tab insert  ·  Esc close"
                } else {
                    " Enter submit  ·  Shift+Enter newline  ·  / commands  ·  /exit close"
                };
                frame.render_widget(
                    Paragraph::new(help).style(Style::default().fg(MUTED)),
                    Rect::new(area.x, area.bottom() - 1, area.width, 1),
                );
            }
            if palette {
                let count = (composer_y - area.y) as usize;
                let offset = selected.saturating_sub(count.saturating_sub(1));
                for (index, (name, label)) in matches.iter().enumerate().skip(offset).take(count) {
                    let row = Rect::new(area.x, area.y + (index - offset) as u16, area.width, 1);
                    let style = if index == selected {
                        Style::default()
                            .fg(TEXT)
                            .bg(SELECTION)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(MUTED)
                    };
                    frame.render_widget(
                        Paragraph::new(format!("   {name:<12} {label}")).style(style),
                        row,
                    );
                }
            }
        })?;
        match event::read()? {
            Event::Paste(text) => {
                let safe: Vec<_> = text
                    .chars()
                    .filter_map(|character| match character {
                        '\n' => Some('\n'),
                        '\r' => None,
                        '\t' => Some(' '),
                        other if other.is_control() => None,
                        other => Some(other),
                    })
                    .collect();
                let length = safe.len();
                input.splice(cursor..cursor, safe);
                cursor += length;
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    KeyCode::Char('c') if ctrl => break None,
                    KeyCode::Char('d') if ctrl && input.is_empty() => break None,
                    KeyCode::Char('p') if ctrl => {
                        palette = !palette;
                        selected = 0;
                    }
                    KeyCode::Esc if palette => palette = false,
                    KeyCode::Esc => {
                        input.clear();
                        cursor = 0;
                    }
                    KeyCode::Tab if palette && !matches.is_empty() => {
                        input = format!("{} ", matches[selected].0).chars().collect();
                        cursor = input.len();
                        palette = false;
                    }
                    KeyCode::Enter if palette && !matches.is_empty() => {
                        break Some(matches[selected].0.to_string())
                    }
                    KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => {
                        input.insert(cursor, '\n');
                        cursor += 1;
                        palette = false;
                    }
                    KeyCode::Enter => break Some(text.trim().to_string()),
                    KeyCode::Up if palette => selected = selected.saturating_sub(1),
                    KeyCode::Down if palette => {
                        selected = (selected + 1).min(matches.len().saturating_sub(1))
                    }
                    KeyCode::Up | KeyCode::Down => {
                        history_index = if key.code == KeyCode::Up {
                            history_index.saturating_sub(1)
                        } else {
                            (history_index + 1).min(history.len())
                        };
                        input = history
                            .get(history_index)
                            .map(|line| line.chars().collect())
                            .unwrap_or_default();
                        cursor = input.len();
                    }
                    KeyCode::Left => cursor = cursor.saturating_sub(1),
                    KeyCode::Right => cursor = (cursor + 1).min(input.len()),
                    KeyCode::Home => cursor = 0,
                    KeyCode::End => cursor = input.len(),
                    KeyCode::Backspace if cursor > 0 => {
                        cursor -= 1;
                        input.remove(cursor);
                        palette = input.first() == Some(&'/') && !input.contains(&' ');
                        selected = 0;
                    }
                    KeyCode::Delete if cursor < input.len() => {
                        input.remove(cursor);
                    }
                    KeyCode::Char(character)
                        if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) =>
                    {
                        input.insert(cursor, character);
                        cursor += 1;
                        palette = input.first() == Some(&'/') && !input.contains(&' ');
                        selected = 0;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    };

    if let Some(text) = submitted.as_deref().filter(|line| !line.is_empty()) {
        let input: Vec<_> = text.chars().collect();
        let (rows, _) = wrap_input(&input, 0, origin.width.saturating_sub(4).max(1) as usize);
        let height = (rows.len() + 2).min(u16::MAX as usize) as u16;
        let style = Style::default().fg(TEXT).bg(SELECTION);
        terminal.insert_before(height, |buffer| {
            buffer.set_style(buffer.area, style);
            for (index, line) in rows
                .iter()
                .take(height.saturating_sub(2) as usize)
                .enumerate()
            {
                let prefix = if index == 0 { " ›  " } else { "    " };
                buffer.set_stringn(
                    0,
                    index as u16 + 1,
                    format!("{prefix}{line}"),
                    origin.width as usize,
                    style,
                );
            }
        })?;
        origin = terminal.get_frame().area();
    }
    terminal.clear()?;
    terminal.show_cursor()?;
    execute!(terminal.backend_mut(), MoveTo(origin.x, origin.y))?;
    drop(raw);
    Ok(submitted)
}

fn wrap_input(input: &[char], cursor: usize, width: usize) -> (Vec<String>, (usize, usize)) {
    let mut rows = vec![String::new()];
    let mut column = 0;
    let mut caret = (0, 0);
    for (index, character) in input.iter().copied().enumerate() {
        let cells = Line::from(character.to_string()).width();
        if character != '\n' && column > 0 && column + cells > width {
            rows.push(String::new());
            column = 0;
        }
        if index == cursor {
            caret = (rows.len() - 1, column);
        }
        if character == '\n' {
            rows.push(String::new());
            column = 0;
        } else {
            rows.last_mut().unwrap().push(character);
            column += cells;
        }
    }
    if cursor == input.len() {
        if column >= width {
            rows.push(String::new());
            column = 0;
        }
        caret = (rows.len() - 1, column);
    }
    (rows, caret)
}

pub fn centered<'a>(lines: Vec<Line<'a>>) -> Paragraph<'a> {
    Paragraph::new(lines).alignment(Alignment::Center)
}

pub fn surface(title: impl Into<Line<'static>>) -> Block<'static> {
    Block::default()
        .title(title)
        .title_style(Style::default().fg(SIGNAL).add_modifier(Modifier::BOLD))
        .padding(ratatui::widgets::Padding::horizontal(1))
        .style(Style::default().fg(TEXT).bg(PANEL))
}

#[cfg(test)]
mod tests {
    use super::wrap_input;

    #[test]
    fn composer_wraps_wide_input_and_keeps_cursor_visible() {
        let text: Vec<_> = "a界b\ncd".chars().collect();
        assert_eq!(
            wrap_input(&text, 3, 3),
            (vec!["a界".into(), "b".into(), "cd".into()], (1, 1))
        );
        assert_eq!(wrap_input(&text, text.len(), 3).1, (2, 2));
    }
}
