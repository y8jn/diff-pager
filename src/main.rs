use std::io::{self, Read};

use crossterm::{
    event::{self, Event, KeyCode, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame, Terminal,
};

// ── Line classification ──────────────────────────────────────────────────────

enum LineKind {
    FileHeader,
    Added,
    Removed,
    Hunk,
    Context,
}

struct DiffLine {
    content: String,
    kind: LineKind,
}

// ── Application state ────────────────────────────────────────────────────────

struct App {
    lines: Vec<DiffLine>,
    /// (start_line_index, display_filename)
    file_sections: Vec<(usize, String)>,
    scroll_y: usize,
    scroll_x: usize,
    term_h: usize,
    term_w: usize,
}

impl App {
    fn new(content: &str) -> Self {
        let raw: Vec<&str> = content.lines().collect();
        let file_sections = parse_file_sections(&raw);
        let lines = raw.iter().map(|l| classify(l)).collect();
        App {
            lines,
            file_sections,
            scroll_y: 0,
            scroll_x: 0,
            term_h: 24,
            term_w: 80,
        }
    }

    fn content_h(&self) -> usize {
        self.term_h.saturating_sub(1)
    }

    fn max_scroll_y(&self) -> usize {
        self.lines.len().saturating_sub(self.content_h())
    }

    fn current_file(&self) -> &str {
        let mut name = "";
        for (idx, n) in &self.file_sections {
            if *idx <= self.scroll_y {
                name = n.as_str();
            } else {
                break;
            }
        }
        if name.is_empty() { "(no diff)" } else { name }
    }

    fn percent(&self) -> usize {
        if self.lines.is_empty() {
            return 100;
        }
        let bottom = (self.scroll_y + self.content_h()).min(self.lines.len());
        bottom * 100 / self.lines.len()
    }

    fn down(&mut self, n: usize) {
        self.scroll_y = (self.scroll_y + n).min(self.max_scroll_y());
    }

    fn up(&mut self, n: usize) {
        self.scroll_y = self.scroll_y.saturating_sub(n);
    }

    fn right(&mut self, n: usize) {
        self.scroll_x += n;
    }

    fn left(&mut self, n: usize) {
        self.scroll_x = self.scroll_x.saturating_sub(n);
    }

    fn top(&mut self) {
        self.scroll_y = 0;
        self.scroll_x = 0;
    }

    fn bottom(&mut self) {
        self.scroll_y = self.max_scroll_y();
    }

    fn next_file(&mut self) {
        for (idx, _) in &self.file_sections {
            if *idx > self.scroll_y {
                self.scroll_y = *idx;
                self.scroll_x = 0;
                return;
            }
        }
    }

    fn prev_file(&mut self) {
        let mut target = None;
        for (idx, _) in &self.file_sections {
            if *idx < self.scroll_y {
                target = Some(*idx);
            } else {
                break;
            }
        }
        if let Some(idx) = target {
            self.scroll_y = idx;
            self.scroll_x = 0;
        }
    }
}

// ── Parsing helpers ──────────────────────────────────────────────────────────

fn parse_file_sections(lines: &[&str]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, raw) in lines.iter().enumerate() {
        let line = strip_ansi(raw);
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // "a/foo/bar.rs b/foo/bar.rs" — take the b/ side to get the new name
            let name = if let Some(pos) = rest.rfind(" b/") {
                rest[pos + 3..].to_string()
            } else {
                // fallback: use everything after "diff --git "
                rest.to_string()
            };
            out.push((i, name));
        }
    }
    out
}

fn classify(raw: &str) -> DiffLine {
    let content = strip_ansi(raw);
    let kind = if is_file_header(&content) {
        LineKind::FileHeader
    } else if content.starts_with("@@") {
        LineKind::Hunk
    } else if content.starts_with('+') {
        LineKind::Added
    } else if content.starts_with('-') {
        LineKind::Removed
    } else {
        LineKind::Context
    };
    DiffLine { content, kind }
}

fn is_file_header(s: &str) -> bool {
    s.starts_with("diff --git ")
        || s.starts_with("index ")
        || s.starts_with("--- ")
        || s.starts_with("+++ ")
        || s.starts_with("new file mode")
        || s.starts_with("deleted file mode")
        || s.starts_with("old mode")
        || s.starts_with("new mode")
        || s.starts_with("rename from")
        || s.starts_with("rename to")
        || s.starts_with("similarity index")
        || s.starts_with("Binary files")
}

/// Strip ANSI SGR escape sequences (e.g. `\x1b[32m`).
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next(); // '['
            for c2 in chars.by_ref() {
                if c2.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ── Rendering ────────────────────────────────────────────────────────────────

fn kind_style(kind: &LineKind) -> Style {
    match kind {
        LineKind::Added => Style::default().fg(Color::Green),
        LineKind::Removed => Style::default().fg(Color::Red),
        LineKind::Hunk => Style::default().fg(Color::Cyan),
        LineKind::FileHeader => Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
        LineKind::Context => Style::default(),
    }
}

fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    app.term_h = area.height as usize;
    app.term_w = area.width as usize;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(area);

    // ── Header ───────────────────────────────────────────────────────────────
    let filename = app.current_file().to_owned();
    let pct = app.percent();
    let file_count = app.file_sections.len();
    // Which file are we on?
    let file_idx = app
        .file_sections
        .iter()
        .filter(|(idx, _)| *idx <= app.scroll_y)
        .count();

    let header_str = if file_count > 0 {
        format!(" {filename}  [{file_idx}/{file_count}]  {pct}% ")
    } else {
        format!(" {filename}  {pct}% ")
    };

    let header = Paragraph::new(header_str).style(
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(header, chunks[0]);

    // ── Diff content ─────────────────────────────────────────────────────────
    let content_h = chunks[1].height as usize;
    let content_w = chunks[1].width as usize;
    let sx = app.scroll_x;

    let visible: Vec<Line> = app
        .lines
        .iter()
        .skip(app.scroll_y)
        .take(content_h)
        .map(|dl| {
            let display: String = dl.content.chars().skip(sx).take(content_w).collect();
            Line::from(Span::styled(display, kind_style(&dl.kind)))
        })
        .collect();

    f.render_widget(Paragraph::new(visible), chunks[1]);
}

// ── Entry point ──────────────────────────────────────────────────────────────

fn main() -> io::Result<()> {
    let mut raw = Vec::new();
    io::stdin().read_to_end(&mut raw)?;
    let content = String::from_utf8_lossy(&raw).into_owned();

    if content.trim().is_empty() {
        eprintln!("No input. Usage:  git diff | diff-pager");
        return Ok(());
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new(&content);

    loop {
        terminal.draw(|f| draw(f, &mut app))?;

        let Event::Key(key) = event::read()? else {
            continue;
        };

        let page = app.content_h().saturating_sub(1).max(1);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        match key.code {
            // Quit
            KeyCode::Char('q') => break,
            KeyCode::Char('c') if ctrl => break,

            // Vertical — less-compatible keybindings
            // Ctrl 修饰键分支必须在无条件字符分支之前，否则永远无法到达
            KeyCode::Char('f') if ctrl => app.down(page),
            KeyCode::Char('b') if ctrl => app.up(page),
            KeyCode::Char('d') if ctrl => app.down(page / 2),
            KeyCode::Char('u') if ctrl => app.up(page / 2),
            KeyCode::Char('j') | KeyCode::Char('e') | KeyCode::Down | KeyCode::Enter => app.down(1),
            KeyCode::Char('k') | KeyCode::Char('y') | KeyCode::Up => app.up(1),
            KeyCode::Char(' ') | KeyCode::Char('f') | KeyCode::PageDown => app.down(page),
            KeyCode::Char('b') | KeyCode::PageUp => app.up(page),
            KeyCode::Char('g') | KeyCode::Home => app.top(),
            KeyCode::Char('G') | KeyCode::End => app.bottom(),

            // Horizontal
            KeyCode::Char('l') | KeyCode::Right => app.right(4),
            KeyCode::Char('h') | KeyCode::Left => app.left(4),

            // File jump
            KeyCode::Char('n') | KeyCode::Char(']') => app.next_file(),
            KeyCode::Char('p') | KeyCode::Char('[') => app.prev_file(),

            _ => {}
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    Ok(())
}
