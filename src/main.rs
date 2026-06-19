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

enum Mode {
    Normal,
    Search,
}

enum SearchDir {
    Forward,
    Backward,
}

struct App {
    lines: Vec<DiffLine>,
    /// (start_line_index, display_filename)
    file_sections: Vec<(usize, String)>,
    scroll_y: usize,
    scroll_x: usize,
    term_h: usize,
    term_w: usize,
    mode: Mode,
    search_dir: SearchDir,
    search_query: String,
    prev_search_query: String,
    search_matches: Vec<usize>,
    search_current: Option<usize>,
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
            mode: Mode::Normal,
            search_dir: SearchDir::Forward,
            search_query: String::new(),
            prev_search_query: String::new(),
            search_matches: Vec::new(),
            search_current: None,
        }
    }

    fn content_h(&self) -> usize {
        // Reserve 1 row for the header; an extra row for the search bar when active.
        let reserved = match self.mode {
            Mode::Search => 2,
            Mode::Normal => 1,
        };
        self.term_h.saturating_sub(reserved)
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

    // ── Search ───────────────────────────────────────────────────────────────

    fn enter_search(&mut self, dir: SearchDir) {
        self.prev_search_query = self.search_query.clone();
        self.search_query.clear();
        self.search_dir = dir;
        self.mode = Mode::Search;
    }

    fn abort_search(&mut self) {
        self.search_query = std::mem::take(&mut self.prev_search_query);
        self.mode = Mode::Normal;
    }

    fn commit_search(&mut self) {
        self.search_matches.clear();
        self.search_current = None;

        if self.search_query.is_empty() {
            return;
        }

        let query = self.search_query.to_lowercase();
        for (i, dl) in self.lines.iter().enumerate() {
            if dl.content.to_lowercase().contains(&query) {
                self.search_matches.push(i);
            }
        }

        if self.search_matches.is_empty() {
            return;
        }

        let idx = match self.search_dir {
            SearchDir::Forward => self
                .search_matches
                .iter()
                .position(|&m| m >= self.scroll_y)
                .unwrap_or(0),
            SearchDir::Backward => {
                let bottom = self.scroll_y + self.content_h();
                self.search_matches
                    .iter()
                    .rposition(|&m| m <= bottom)
                    .unwrap_or(self.search_matches.len() - 1)
            }
        };

        self.search_current = Some(idx);
        self.scroll_to_match(idx);
    }

    fn scroll_to_match(&mut self, idx: usize) {
        if let Some(&line) = self.search_matches.get(idx) {
            let half = self.content_h() / 2;
            self.scroll_y = line.saturating_sub(half).min(self.max_scroll_y());
        }
    }

    fn next_match(&mut self) {
        if self.search_matches.is_empty() {
            return;
        }
        let next = match self.search_current {
            Some(cur) => (cur + 1) % self.search_matches.len(),
            None => 0,
        };
        self.search_current = Some(next);
        self.scroll_to_match(next);
    }

    fn prev_match(&mut self) {
        if self.search_matches.is_empty() {
            return;
        }
        let prev = match self.search_current {
            Some(cur) => {
                if cur == 0 {
                    self.search_matches.len() - 1
                } else {
                    cur - 1
                }
            }
            None => self.search_matches.len() - 1,
        };
        self.search_current = Some(prev);
        self.scroll_to_match(prev);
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

/// Render a line with search matches highlighted. `is_current` marks the active match.
fn highlight_line(
    content: &str,
    sx: usize,
    content_w: usize,
    query: &str,
    base_style: Style,
    is_current: bool,
) -> Line<'static> {
    let display: String = content.chars().skip(sx).take(content_w).collect();

    let match_style = if is_current {
        Style::default()
            .bg(Color::LightYellow)
            .fg(Color::Black)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().bg(Color::Yellow).fg(Color::Black)
    };

    let lower_q = query.to_lowercase();
    let lower_d = display.to_lowercase();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut pos = 0usize;

    loop {
        match lower_d[pos..].find(lower_q.as_str()) {
            None => {
                if pos < display.len() {
                    spans.push(Span::styled(display[pos..].to_string(), base_style));
                }
                break;
            }
            Some(rel) => {
                let abs = pos + rel;
                let end = abs + lower_q.len();
                if abs > pos {
                    spans.push(Span::styled(display[pos..abs].to_string(), base_style));
                }
                spans.push(Span::styled(display[abs..end].to_string(), match_style));
                pos = end;
                if pos >= display.len() {
                    break;
                }
            }
        }
    }

    Line::from(spans)
}

fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    app.term_h = area.height as usize;
    app.term_w = area.width as usize;

    let in_search = matches!(app.mode, Mode::Search);

    // Header occupies row 0; search bar (when active) occupies the last row.
    // Use a 2-chunk layout so content height is computed by the layout engine,
    // then render the search bar at an explicit absolute position.
    let content_rows = if in_search {
        area.height.saturating_sub(2)
    } else {
        area.height.saturating_sub(1)
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(content_rows)])
        .split(area);

    // ── Header ───────────────────────────────────────────────────────────────
    let filename = app.current_file().to_owned();
    let pct = app.percent();
    let file_count = app.file_sections.len();
    let file_idx = app
        .file_sections
        .iter()
        .filter(|(idx, _)| *idx <= app.scroll_y)
        .count();

    let search_status = if in_search {
        let dir = if matches!(app.search_dir, SearchDir::Forward) { "/" } else { "?" };
        format!("  [{dir}search]")
    } else if !app.search_matches.is_empty() {
        let cur = app.search_current.map(|i| i + 1).unwrap_or(0);
        format!("  [{}/{}]", cur, app.search_matches.len())
    } else if !app.search_query.is_empty() {
        "  [no match]".to_string()
    } else {
        String::new()
    };

    let header_str = if file_count > 0 {
        format!(" {filename}  [{file_idx}/{file_count}]  {pct}%{search_status} ")
    } else {
        format!(" {filename}  {pct}%{search_status} ")
    };

    let header_bg = if in_search { Color::Yellow } else { Color::Cyan };
    let header = Paragraph::new(header_str).style(
        Style::default()
            .fg(Color::Black)
            .bg(header_bg)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(header, chunks[0]);

    // ── Diff content ─────────────────────────────────────────────────────────
    let content_h = chunks[1].height as usize;
    let content_w = chunks[1].width as usize;
    let sx = app.scroll_x;

    let current_line = app.search_current.and_then(|i| app.search_matches.get(i).copied());
    let query = app.search_query.clone();

    let visible: Vec<Line> = app
        .lines
        .iter()
        .enumerate()
        .skip(app.scroll_y)
        .take(content_h)
        .map(|(i, dl)| {
            let base = kind_style(&dl.kind);
            if !query.is_empty() && app.search_matches.binary_search(&i).is_ok() {
                highlight_line(&dl.content, sx, content_w, &query, base, current_line == Some(i))
            } else {
                let display: String = dl.content.chars().skip(sx).take(content_w).collect();
                Line::from(Span::styled(display, base))
            }
        })
        .collect();

    f.render_widget(Paragraph::new(visible), chunks[1]);

    // ── Search bar (explicit absolute position at the last terminal row) ──────
    if in_search && area.height >= 2 {
        let search_rect = ratatui::layout::Rect {
            x: area.x,
            y: area.y + area.height - 1,
            width: area.width,
            height: 1,
        };
        let prefix = if matches!(app.search_dir, SearchDir::Forward) { "/" } else { "?" };
        f.render_widget(ratatui::widgets::Clear, search_rect);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(Color::Yellow)
                        .bg(Color::Black)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    app.search_query.clone(),
                    Style::default().fg(Color::White).bg(Color::Black),
                ),
            ])),
            search_rect,
        );
    }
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

        match app.mode {
            // ── Search input mode ────────────────────────────────────────────
            Mode::Search => match key.code {
                KeyCode::Esc => app.abort_search(),
                KeyCode::Enter => {
                    app.mode = Mode::Normal;
                    app.commit_search();
                }
                KeyCode::Backspace => {
                    app.search_query.pop();
                }
                KeyCode::Char(c) => app.search_query.push(c),
                _ => {}
            },

            // ── Normal mode ──────────────────────────────────────────────────
            Mode::Normal => {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                let page = app.content_h().saturating_sub(1).max(1);

                match key.code {
                    // Quit
                    KeyCode::Char('q') => break,
                    KeyCode::Char('c') if ctrl => break,

                    // Enter search (/ forward, ? backward)
                    KeyCode::Char('/') => app.enter_search(SearchDir::Forward),
                    KeyCode::Char('?') => app.enter_search(SearchDir::Backward),

                    // Search navigation — takes priority over file jump when matches exist
                    KeyCode::Char('n') if !app.search_matches.is_empty() => app.next_match(),
                    KeyCode::Char('N') if !app.search_matches.is_empty() => app.prev_match(),

                    // Vertical — less-compatible keybindings
                    // Ctrl 修饰键分支必须在无条件字符分支之前，否则永远无法到达
                    KeyCode::Char('f') if ctrl => app.down(page),
                    KeyCode::Char('b') if ctrl => app.up(page),
                    KeyCode::Char('d') if ctrl => app.down(page / 2),
                    KeyCode::Char('u') if ctrl => app.up(page / 2),
                    KeyCode::Char('j') | KeyCode::Char('e') | KeyCode::Down | KeyCode::Enter => {
                        app.down(1)
                    }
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
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    Ok(())
}
