//! Shared terminal styling and the native chat composer.
use std::io::{self, IsTerminal, Write};

use anyhow::Result;
use crossterm::{
    cursor::MoveTo,
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
        KeyModifiers,
    },
    execute,
    style::{Attribute, Print, ResetColor, SetAttribute, SetForegroundColor},
    terminal::{disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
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
    ("/connect", "Connect Telegram"),
    ("/mcp", "Manage MCP servers"),
    ("/profile", "View your profile"),
    ("/resume", "Import a résumé"),
    ("/status", "See the search queue"),
    ("/dashboard", "Review opportunities and activity"),
    ("/run", "Run the discovery pipeline"),
    ("/drafts", "Review outreach drafts"),
    ("/apply", "Review applications"),
    ("/model", "Choose a model"),
    ("/settings", "Open settings"),
    ("/sources", "View discovery sources"),
    ("/evidence", "Search profile evidence"),
    ("/clear", "Start a fresh conversation"),
    ("/help", "Browse all commands"),
    ("/quit", "Close the console"),
];

pub fn print_chat_home(mode: &str, model: &str) -> Result<()> {
    let mut out = io::stdout();
    writeln!(out)?;
    write_setup_heading(&mut out, "Get Hired  /  Career chat")?;
    writeln!(out, "  {model}  ·  {mode}\n")?;
    writeln!(out, "  Ask about your search or type / for commands.\n")?;
    Ok(())
}

pub fn is_interactive() -> bool {
    io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && std::env::var("TERM").as_deref() != Ok("dumb")
}

struct RawInput;

impl Drop for RawInput {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), DisableBracketedPaste);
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
                KeyCode::Enter => break Some(selected),
                KeyCode::Esc => break None,
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break None,
                KeyCode::Char(digit) if digit.is_ascii_digit() => {
                    if let Some(index) = choices
                        .iter()
                        .position(|(value, _)| value.starts_with(digit))
                    {
                        break Some(index);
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
    Ok(answer)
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
            let prompt = Rect::new(area.x, area.y, area.width, area.height.min(1));
            let available = area.width.saturating_sub(4);
            let mut start = 0;
            while start < cursor
                && Line::from(input[start..cursor].iter().collect::<String>()).width()
                    >= available as usize
            {
                start += 1;
            }
            let visible = input[start..].iter().collect::<String>();
            let caret = Line::from(input[start..cursor].iter().collect::<String>()).width() as u16;
            let hint = if palette {
                "Filter commands"
            } else {
                "Ask about your search, or type /"
            };
            let value = if input.is_empty() {
                Span::styled(hint, Style::default().fg(MUTED))
            } else {
                Span::styled(visible, Style::default().fg(TEXT))
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" › ", Style::default().fg(SIGNAL)),
                    value,
                ]))
                .style(Style::default().bg(PANEL)),
                prompt,
            );
            if area.width > 3 {
                frame.set_cursor_position((area.x + 3 + caret.min(available), area.y));
            }
            if area.height > 1 {
                let help = if palette {
                    " ↑↓  select    Enter  run    Tab  insert    Esc  close"
                } else {
                    " Enter  submit    Ctrl+P  commands    ↑↓  history"
                };
                frame.render_widget(
                    Paragraph::new(help).style(Style::default().fg(MUTED)),
                    Rect::new(area.x, area.y + 1, area.width, 1),
                );
            }
            if palette {
                let count = (area.height.saturating_sub(2)) as usize;
                let offset = selected.saturating_sub(count.saturating_sub(1));
                for (index, (name, label)) in matches.iter().enumerate().skip(offset).take(count) {
                    let row =
                        Rect::new(area.x, area.y + 2 + (index - offset) as u16, area.width, 1);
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
                        '\r' | '\n' | '\t' => Some(' '),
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

    terminal.clear()?;
    terminal.show_cursor()?;
    execute!(terminal.backend_mut(), MoveTo(origin.x, origin.y))?;
    drop(raw);
    if let Some(line) = submitted.as_deref().filter(|line| !line.is_empty()) {
        execute!(io::stdout(), Print(format!(" › {line}\r\n")))?;
    }
    Ok(submitted)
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
