//! Terminal output: progress bars, yes/no questions, and keeping a console window open
//! long enough to read an error.

use std::io::{self, BufRead, IsTerminal, Write};
use std::time::{Duration, Instant};

/// A one-line progress bar on stderr. Prints nothing when stderr isn't a terminal.
pub struct Progress {
    label: &'static str,
    last: Option<Instant>,
    enabled: bool,
}

impl Progress {
    pub fn new(label: &'static str) -> Self {
        Self {
            label,
            last: None,
            enabled: io::stderr().is_terminal(),
        }
    }

    pub fn update(&mut self, done: u64, total: Option<u64>) {
        let finished = total.is_some_and(|t| done >= t);
        if !self.enabled
            || (!finished
                && self
                    .last
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(100)))
        {
            return;
        }
        self.last = Some(Instant::now());
        eprint!("\r{}", render(self.label, done, total));
        let _ = io::stderr().flush();
    }

    pub fn finish(&mut self) {
        if self.enabled && self.last.is_some() {
            eprintln!();
        }
    }
}

fn render(label: &str, done: u64, total: Option<u64>) -> String {
    const WIDTH: usize = 30;
    let mb = |b: u64| b as f64 / 1_048_576.0;
    match total.filter(|&t| t > 0) {
        Some(total) => {
            let frac = (done as f64 / total as f64).min(1.0);
            let filled = (frac * WIDTH as f64).round() as usize;
            format!(
                "{label} [{}{}] {:>5.1} / {:.1} MB {:>3}%",
                "#".repeat(filled),
                "-".repeat(WIDTH - filled),
                mb(done),
                mb(total),
                (frac * 100.0).round() as u32
            )
        }
        None => format!("{label} {:.1} MB", mb(done)),
    }
}

/// Asks a yes/no question. `None` when there's no one to ask (stdin isn't a terminal).
pub fn confirm(question: &str) -> Option<bool> {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        return None;
    }
    loop {
        print!("{question} [y/n] ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        if stdin.lock().read_line(&mut line).ok()? == 0 {
            return None;
        }
        match line.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Some(true),
            "n" | "no" => return Some(false),
            _ => {}
        }
    }
}

/// When the updater has a console window to itself (it was started by the app or by
/// double-clicking), waits for Enter so the window doesn't vanish before it's read.
pub fn pause_if_own_window() {
    if owns_console() && io::stdin().is_terminal() {
        eprint!("\nPress Enter to close...");
        let _ = io::stdin().lock().read_line(&mut String::new());
    }
}

#[cfg(windows)]
fn owns_console() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleProcessList;
    let mut ids = [0u32; 2];
    // Only this process is attached: the console was created for it.
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 }
}

#[cfg(not(windows))]
fn owns_console() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_bar() {
        let line = render("Downloading", 512 * 1024, Some(1024 * 1024));
        assert!(line.contains("[###############---------------]"), "{line}");
        assert!(line.ends_with(" 50%"), "{line}");
        assert_eq!(render("Downloading", 1_048_576, None), "Downloading 1.0 MB");
    }
}
