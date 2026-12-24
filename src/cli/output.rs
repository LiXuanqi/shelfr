//! Presentation only. Width is measured on plain text before any ANSI is added.
use super::Cli;
use clap::{
    ColorChoice,
    builder::styling::{AnsiColor, Style},
};
use std::{
    env,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};
use unicode_width::UnicodeWidthStr;

pub(super) const STRONG: Style = Style::new().bold();
pub(super) const DIM: Style = Style::new().dimmed();
pub(super) const PATH: Style = AnsiColor::Cyan.on_default();
pub(super) const OK: Style = AnsiColor::Green.on_default();
pub(super) const WARN: Style = AnsiColor::Yellow.on_default();
pub(super) const BAD: Style = AnsiColor::Red.on_default();

#[derive(Default)]
pub(super) struct Ui {
    pub json: bool,
    pub interactive: bool,
    pub tty: bool,
    pub quiet: bool,
    pub verbose: bool,
    pub full: bool,
    width: usize,
    color: bool,
    err_color: bool,
    home: Option<PathBuf>,
}

pub(super) fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

pub(super) fn count(n: usize, noun: &str) -> String {
    let suffix = if n == 1 { "" } else { "s" };
    format!("{n} {noun}{suffix}")
}

fn paint(enabled: bool, style: Style, s: &str) -> String {
    if enabled && !s.is_empty() {
        format!("{style}{s}{style:#}")
    } else {
        s.into()
    }
}

impl Ui {
    pub fn new(cli: &Cli) -> Self {
        let tty = io::stdout().is_terminal();
        let color = |terminal| {
            !cli.json
                && match cli.color {
                    ColorChoice::Always => true,
                    ColorChoice::Never => false,
                    _ => {
                        terminal
                            && env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
                            && env::var("TERM").as_deref() != Ok("dumb")
                    }
                }
        };
        let width = terminal_size::terminal_size_of(io::stdout())
            .map(|(w, _)| usize::from(w.0))
            .filter(|w| *w > 0)
            .unwrap_or(80);
        Self {
            tty,
            interactive: tty && io::stdin().is_terminal() && !cli.json,
            width,
            home: env::home_dir(),
            color: color(tty),
            err_color: color(io::stderr().is_terminal()),
            json: cli.json,
            quiet: cli.quiet,
            verbose: cli.verbose,
            full: cli.full || !tty,
        }
    }
    pub fn style(&self, style: Style, text: &str) -> String {
        paint(self.color, style, text)
    }
    pub fn diagnostic(&self, style: Style, label: &str, message: &str) {
        eprintln!("{} {}", paint(self.err_color, style, label), clean(message));
    }
    pub fn hint(&self, message: &str) {
        if self.tty && !self.quiet {
            println!("\n{}", self.style(DIM, message));
        }
    }
    pub fn path(&self, p: &Path) -> String {
        if self.tty
            && !self.verbose
            && !self.full
            && let Some(home) = &self.home
            && let Ok(tail) = p.strip_prefix(home)
        {
            return clean(&Path::new("~").join(tail).to_string_lossy());
        }
        clean(&p.to_string_lossy())
    }
    pub fn field(&self, label: &str, value: &str) {
        let key = self.style(DIM, &format!("{label:<14}"));
        let value = clean(value);
        let value = if self.tty && value.width() + 16 > self.width {
            format!("\n    {value}")
        } else {
            value
        };
        println!("  {key}{value}");
    }
    pub fn location(&self, label: &str, p: &Path) {
        let value = self.path(p);
        let sep = if self.tty && value.width() + 16 > self.width {
            "\n    "
        } else {
            ""
        };
        println!(
            "  {}{sep}{}",
            self.style(DIM, &format!("{label:<14}")),
            self.style(PATH, &value)
        );
    }
    pub fn paragraph(&self, s: &str) {
        let s = clean(s);
        if self.tty {
            for line in textwrap::wrap(&s, self.width.clamp(12, 96) - 2) {
                println!("  {line}");
            }
        } else {
            println!("  {s}");
        }
    }
    fn highlighted(&self, text: &str, query: &str, base: Style) -> String {
        if !self.color || query.is_empty() {
            return self.style(base, text);
        }
        // Only slice at original character boundaries, including case expansions.
        let mut rest = text;
        let mut result = String::new();
        let lower = text.to_lowercase();
        if lower.len() != text.len() {
            return self.style(base, text);
        }
        for (start, matched) in lower.match_indices(query) {
            let Some(part) = text.get(start..start + matched.len()) else {
                continue;
            };
            let offset = text.len() - rest.len();
            result += &self.style(base, &text[offset..start]);
            result += &self.style(WARN.bold(), part);
            rest = &text[start + part.len()..];
        }
        result + &self.style(base, rest)
    }
    pub fn section(&self, title: &str, rows: &[(String, String)], query: &str) {
        if rows.is_empty() {
            return;
        }
        if self.tty && !self.quiet {
            println!("\n{}", self.style(DIM, title));
        }
        print!("{}", self.results(rows, query));
    }

    pub fn results(&self, rows: &[(String, String)], query: &str) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let col = rows.iter().map(|r| r.0.width()).max().unwrap_or(0) + 3;
        let stacked = self.tty && self.width < col + 30;
        let width = self
            .width
            .saturating_sub(if stacked { 2 } else { col })
            .max(4);
        for (name, description) in rows {
            let description = clean(description);
            let label = if let Some((prefix, item)) = name.split_once('/') {
                format!(
                    "{}{}",
                    self.highlighted(&format!("{prefix}/"), query, DIM),
                    self.highlighted(item, query, STRONG)
                )
            } else {
                self.highlighted(name, query, STRONG)
            };
            if !self.tty {
                writeln!(
                    out,
                    "{label}\t{}",
                    self.highlighted(&description, query, Style::new())
                )
                .unwrap();
                continue;
            }
            let indent = if stacked {
                "  ".into()
            } else {
                " ".repeat(col)
            };
            if stacked {
                writeln!(out, "{label}").unwrap();
                write!(out, "  ").unwrap();
            } else {
                write!(out, "{label}{}", " ".repeat(col - name.width())).unwrap();
            }
            // A description-only hit may be far beyond the first visible line.
            let mut excerpt = description;
            if !self.full && !query.is_empty() && !name.to_lowercase().contains(query) {
                let lower = excerpt.to_lowercase();
                if lower.len() == excerpt.len()
                    && let Some(pos) = lower.find(query)
                    && let Some(prefix) = excerpt.get(..pos)
                    && prefix.width() + query.width() >= width
                {
                    let mut start = pos;
                    for word in prefix.split_inclusive(' ').rev() {
                        if excerpt[start - word.len()..pos].width()
                            > width.saturating_sub(query.width() + 3) / 2
                        {
                            break;
                        }
                        start -= word.len();
                    }
                    excerpt = format!("… {}", &excerpt[start..]);
                }
            }
            let lines = textwrap::wrap(&excerpt, width);
            let limit = if self.full {
                usize::MAX
            } else if stacked {
                2
            } else {
                1
            };
            for (i, line) in lines.iter().take(limit).enumerate() {
                if i > 0 {
                    out += &indent;
                }
                let mut line = line.to_string();
                if i + 1 == limit && lines.len() > limit {
                    if line.width() >= width {
                        if let Some((prefix, _)) = line.rsplit_once(' ') {
                            line.truncate(prefix.len());
                        } else {
                            while line.width() >= width {
                                line.pop();
                            }
                        }
                    }
                    line.push('…');
                }
                writeln!(out, "{}", self.highlighted(&line, query, Style::new())).unwrap();
            }
            if lines.is_empty() {
                out.push('\n');
            }
        }
        out
    }
    pub fn table<const N: usize>(&self, headers: [&str; N], rows: &[[String; N]]) {
        let widths: [usize; N] = std::array::from_fn(|i| {
            rows.iter()
                .map(|r| r[i].width())
                .max()
                .unwrap_or(0)
                .max(headers[i].width())
        });
        if self.tty && widths.iter().sum::<usize>() + 3 * (N - 1) > self.width {
            for row in rows {
                println!("{}", self.style(STRONG, &row[0]));
                for i in 1..N {
                    self.field(headers[i], &row[i]);
                }
            }
            return;
        }
        if self.tty {
            for (i, h) in headers.iter().enumerate() {
                print!("{}", self.style(DIM, h));
                if i + 1 < N {
                    print!("{}", " ".repeat(widths[i] + 3 - h.width()));
                }
            }
            println!();
        }
        for row in rows {
            for (i, s) in row.iter().enumerate() {
                let style = match headers[i] {
                    "SOURCE" => PATH,
                    "STATUS" if s == "available" => OK,
                    "STATUS" => BAD,
                    _ if i == 0 => STRONG,
                    _ => Style::new(),
                };
                print!("{}", self.style(style, s));
                if i + 1 < N {
                    if self.tty {
                        print!("{}", " ".repeat(widths[i] + 3 - s.width()));
                    } else {
                        print!("\t");
                    }
                }
            }
            println!();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn console(width: usize) -> Ui {
        Ui {
            tty: true,
            width,
            ..Default::default()
        }
    }

    #[test]
    fn aligned_and_stacked_results() {
        let rows = [
            ("dev/one".into(), "Write prose.".into()),
            ("dev/second".into(), "Edit technical documentation.".into()),
        ];
        assert_eq!(
            console(80).results(&rows, ""),
            "dev/one      Write prose.\ndev/second   Edit technical documentation.\n"
        );
        assert_eq!(
            console(24).results(&rows, ""),
            "dev/one\n  Write prose.\ndev/second\n  Edit technical\n  documentation.\n"
        );
    }

    #[test]
    fn descriptions_fit_unicode_cells_and_keep_late_matches() {
        let rows = [(
            "demo/skill".into(),
            "日本語の説明 ".repeat(10) + "Needle for the reader",
        )];
        let mut ui = console(50);
        let clipped = ui.results(&rows, "");
        assert!(clipped.ends_with("…\n"));
        assert!(clipped.trim_end().width() <= 50);
        assert!(ui.results(&rows, "needle").contains("Needle"));
        ui.full = true;
        let full = ui.results(&rows, "");
        assert!(full.contains("Needle") && full.lines().all(|s| s.width() <= 50));
    }

    #[test]
    fn styling_starts_after_sanitizing_untrusted_data() {
        let rows = [("demo/test".into(), "TEST\u{1b}[31m\nbad\u{202e}".into())];
        let mut ui = console(80);
        assert_eq!(ui.results(&rows, "test"), "demo/test   TEST [31m bad\n");
        ui.color = true;
        let styled = ui.results(&rows, "test");
        assert!(styled.contains(&ui.style(WARN.bold(), "TEST")));
        assert!(!styled.contains("\u{1b}[31m"));
    }
}
