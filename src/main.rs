use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    style::{Color, Print, ResetColor, SetForegroundColor},
    terminal::{self, Clear, ClearType},
    QueueableCommand,
};

const MAX_VISIBLE: usize = 10;
const HISTORY_LIMIT: usize = 50;

struct Server {
    name: String,
    address: String,
    user: Option<String>,
}

impl Server {
    fn target(&self) -> String {
        match &self.user {
            Some(u) => format!("{}@{}", u, self.address),
            None => self.address.clone(),
        }
    }
}

fn home() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .expect("HOME environment variable is not set")
}

fn config_path() -> PathBuf {
    home().join(".sshimrc")
}

fn history_path() -> PathBuf {
    home().join(".sshim_history")
}

fn current_user() -> Option<String> {
    env::var("USER").ok().or_else(|| env::var("LOGNAME").ok())
}

fn parse_servers(content: &str, default_user: Option<&str>) -> Result<Vec<Server>, String> {
    let mut servers = Vec::new();
    for (i, raw) in content.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let name = parts.next().unwrap().to_string();
        let address = parts
            .next()
            .ok_or_else(|| format!("line {}: '{}' is missing an address", i + 1, name))?
            .to_string();
        let user = parts
            .next()
            .map(String::from)
            .or_else(|| default_user.map(String::from));
        if parts.next().is_some() {
            return Err(format!(
                "line {}: too many fields (expected: <name> <address> [user])",
                i + 1
            ));
        }
        servers.push(Server { name, address, user });
    }
    Ok(servers)
}

fn load_servers() -> Result<Vec<Server>, String> {
    let path = config_path();
    let content = fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    parse_servers(&content, current_user().as_deref())
}

fn load_history() -> Vec<String> {
    fs::read_to_string(history_path())
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

fn record_use(name: &str) {
    let mut history = load_history();
    history.retain(|h| h != name);
    history.insert(0, name.to_string());
    history.truncate(HISTORY_LIMIT);
    let mut data = history.join("\n");
    data.push('\n');
    let _ = fs::write(history_path(), data);
}

fn ranked<'a>(servers: &'a [Server], history: &[String], query: &str) -> Vec<&'a Server> {
    let q = query.to_lowercase();
    let matches: Vec<&Server> = servers
        .iter()
        .filter(|s| {
            q.is_empty()
                || s.name.to_lowercase().contains(&q)
                || s.address.to_lowercase().contains(&q)
        })
        .collect();

    let mut out: Vec<&Server> = Vec::new();
    for h in history {
        if let Some(s) = matches.iter().find(|s| &s.name == h) {
            if !out.iter().any(|x| x.name == s.name) {
                out.push(*s);
            }
        }
    }
    for s in &matches {
        if !out.iter().any(|x| x.name == s.name) {
            out.push(*s);
        }
    }
    out.truncate(MAX_VISIBLE);
    out
}

struct Ui {
    query: String,
    selected: usize,
    prev_lines: u16,
}

fn render(
    stdout: &mut io::Stdout,
    ui: &Ui,
    items: &[&Server],
    name_width: usize,
) -> io::Result<u16> {
    if ui.prev_lines > 0 {
        stdout.queue(cursor::MoveUp(ui.prev_lines))?;
    }
    stdout.queue(cursor::MoveToColumn(0))?;
    stdout.queue(Clear(ClearType::FromCursorDown))?;

    stdout.queue(SetForegroundColor(Color::Cyan))?;
    stdout.queue(Print("? "))?;
    stdout.queue(ResetColor)?;
    stdout.queue(Print("Select server: "))?;
    stdout.queue(Print(&ui.query))?;
    stdout.queue(Print("\r\n"))?;

    let mut lines: u16 = 1;
    if items.is_empty() {
        stdout.queue(SetForegroundColor(Color::DarkGrey))?;
        stdout.queue(Print("  (no matches)\r\n"))?;
        stdout.queue(ResetColor)?;
        lines += 1;
    } else {
        for (i, item) in items.iter().enumerate() {
            let padded = format!("{:<width$}", item.name, width = name_width);
            if i == ui.selected {
                stdout.queue(SetForegroundColor(Color::Cyan))?;
                stdout.queue(Print("\u{276f} "))?;
                stdout.queue(Print(&padded))?;
                stdout.queue(ResetColor)?;
            } else {
                stdout.queue(Print("  "))?;
                stdout.queue(Print(&padded))?;
            }
            stdout.queue(Print("  "))?;
            stdout.queue(SetForegroundColor(Color::DarkGrey))?;
            stdout.queue(Print(item.target()))?;
            stdout.queue(ResetColor)?;
            stdout.queue(Print("\r\n"))?;
            lines += 1;
        }
    }

    stdout.flush()?;
    Ok(lines)
}

fn clear_ui(stdout: &mut io::Stdout, lines: u16) -> io::Result<()> {
    if lines > 0 {
        stdout.queue(cursor::MoveUp(lines))?;
    }
    stdout.queue(cursor::MoveToColumn(0))?;
    stdout.queue(Clear(ClearType::FromCursorDown))?;
    stdout.flush()
}

fn run() -> io::Result<Option<(String, String)>> {
    let servers = match load_servers() {
        Ok(s) if !s.is_empty() => s,
        Ok(_) => {
            eprintln!("sshim: {} is empty", config_path().display());
            eprintln!("help: add one server per line: <name> <address> [user]");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("sshim: {}", e);
            eprintln!("help: each line should be: <name> <address> [user]");
            std::process::exit(1);
        }
    };
    let history = load_history();
    let name_width = servers.iter().map(|s| s.name.len()).max().unwrap_or(0);

    let mut stdout = io::stdout();
    terminal::enable_raw_mode()?;

    let mut ui = Ui {
        query: String::new(),
        selected: 0,
        prev_lines: 0,
    };

    let result = loop {
        let items = ranked(&servers, &history, &ui.query);
        if ui.selected >= items.len() {
            ui.selected = items.len().saturating_sub(1);
        }

        match render(&mut stdout, &ui, &items, name_width) {
            Ok(n) => ui.prev_lines = n,
            Err(e) => break Err(e),
        }

        let ev = match event::read() {
            Ok(e) => e,
            Err(e) => break Err(e),
        };

        if let Event::Key(KeyEvent {
            code,
            modifiers,
            kind,
            ..
        }) = ev
        {
            if kind != KeyEventKind::Press && kind != KeyEventKind::Repeat {
                continue;
            }
            match (code, modifiers) {
                (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                    break Ok(None);
                }
                (KeyCode::Char('d'), KeyModifiers::CONTROL) if ui.query.is_empty() => {
                    break Ok(None);
                }
                (KeyCode::Enter, _) => {
                    if let Some(choice) = items.get(ui.selected) {
                        let name = choice.name.clone();
                        let target = choice.target();
                        record_use(&name);
                        break Ok(Some((name, target)));
                    }
                }
                (KeyCode::Up, _) => {
                    if ui.selected > 0 {
                        ui.selected -= 1;
                    }
                }
                (KeyCode::Down, _) => {
                    if ui.selected + 1 < items.len() {
                        ui.selected += 1;
                    }
                }
                (KeyCode::Backspace, _) => {
                    ui.query.pop();
                    ui.selected = 0;
                }
                (KeyCode::Char('u'), KeyModifiers::CONTROL) => {
                    ui.query.clear();
                    ui.selected = 0;
                }
                (KeyCode::Char(c), m)
                    if !m.contains(KeyModifiers::CONTROL) && !m.contains(KeyModifiers::ALT) =>
                {
                    ui.query.push(c);
                    ui.selected = 0;
                }
                _ => {}
            }
        }
    };

    let _ = clear_ui(&mut stdout, ui.prev_lines);
    terminal::disable_raw_mode()?;
    result
}

fn print_help() {
    println!("sshim — inline ssh picker");
    println!();
    println!("USAGE:");
    println!("  sshim");
    println!();
    println!("CONFIG (~/.sshimrc):");
    println!("  one server per line: <name> <address> [user]");
    println!("  user defaults to $USER if omitted");
    println!("  lines starting with '#' are comments");
    println!();
    println!("  example:");
    println!("    prod-web  web1.example.com   deploy");
    println!("    prod-db   10.0.1.5");
    println!("    bastion   bastion.example.com ubuntu");
    println!();
    println!("HISTORY:");
    println!("  ~/.sshim_history  most-recent-first list of selected names");
    println!();
    println!("KEYS:");
    println!("  \u{2191} / \u{2193}     move selection");
    println!("  <type>    filter on name or address");
    println!("  <enter>   connect via ssh");
    println!("  <esc>     cancel");
}

fn main() {
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "--version" => {
                println!("sshim {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            other => {
                eprintln!("sshim: unknown argument: {}", other);
                std::process::exit(2);
            }
        }
    }

    match run() {
        Ok(Some((name, target))) => {
            println!("Connecting to {}...", name);
            let err = Command::new("ssh").arg(&target).exec();
            eprintln!("sshim: failed to exec ssh: {}", err);
            std::process::exit(127);
        }
        Ok(None) => std::process::exit(130),
        Err(e) => {
            let _ = terminal::disable_raw_mode();
            eprintln!("sshim: {}", e);
            std::process::exit(1);
        }
    }
}
