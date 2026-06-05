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

fn ssh_config_path() -> PathBuf {
    home().join(".ssh").join("config")
}

fn history_path() -> PathBuf {
    home().join(".sshim_history")
}

fn current_user() -> Option<String> {
    env::var("USER").ok().or_else(|| env::var("LOGNAME").ok())
}

/// One `Host` block from ssh_config while it is being accumulated.
struct Block {
    aliases: Vec<String>,
    hostname: Option<String>,
    user: Option<String>,
}

/// Split an ssh_config line into its lowercased keyword and the remaining
/// argument string. ssh accepts `Keyword value`, `Keyword=value`, and
/// `Keyword = value`; keywords are case-insensitive.
fn split_keyword(line: &str) -> (String, &str) {
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let keyword = line[..end].to_lowercase();
    let rest = line[end..].trim_start();
    let rest = rest.strip_prefix('=').map(str::trim_start).unwrap_or(rest);
    (keyword, rest)
}

/// Strip a single pair of surrounding double quotes, if present.
fn unquote(token: &str) -> &str {
    token
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(token)
}

/// True for `Host` patterns we can't turn into a concrete connectable host:
/// wildcards (`*`, `?`) and negations (`!host`).
fn is_pattern(token: &str) -> bool {
    token.starts_with('!') || token.contains('*') || token.contains('?')
}

/// Emit one Server per non-wildcard alias in the finished block.
fn flush_block(block: Option<Block>, default_user: Option<&str>, out: &mut Vec<Server>) {
    if let Some(b) = block {
        for alias in b.aliases {
            out.push(Server {
                address: b.hostname.clone().unwrap_or_else(|| alias.clone()),
                user: b.user.clone().or_else(|| default_user.map(String::from)),
                name: alias,
            });
        }
    }
}

/// Parse `~/.ssh/config`-style content into a list of connectable servers.
///
/// Each `Host` block contributes one entry per concrete (non-wildcard) alias.
/// `HostName` becomes the displayed address (falling back to the alias itself)
/// and `User` the displayed user (falling back to `default_user`). `Match`
/// blocks and wildcard patterns like `Host *` are skipped, since they describe
/// defaults rather than a single host you can pick.
fn parse_servers(content: &str, default_user: Option<&str>) -> Vec<Server> {
    let mut servers = Vec::new();
    let mut block: Option<Block> = None;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (keyword, rest) = split_keyword(line);
        match keyword.as_str() {
            "host" => {
                flush_block(block.take(), default_user, &mut servers);
                let aliases = rest
                    .split_whitespace()
                    .map(unquote)
                    .filter(|t| !t.is_empty() && !is_pattern(t))
                    .map(String::from)
                    .collect();
                block = Some(Block {
                    aliases,
                    hostname: None,
                    user: None,
                });
            }
            "match" => {
                // Match blocks are conditional and we can't evaluate them, so
                // stop attributing options to the previous Host block.
                flush_block(block.take(), default_user, &mut servers);
            }
            "hostname" => {
                if let Some(b) = block.as_mut() {
                    if let Some(tok) = rest.split_whitespace().next() {
                        b.hostname = Some(unquote(tok).to_string());
                    }
                }
            }
            "user" => {
                if let Some(b) = block.as_mut() {
                    if let Some(tok) = rest.split_whitespace().next() {
                        b.user = Some(unquote(tok).to_string());
                    }
                }
            }
            _ => {}
        }
    }
    flush_block(block.take(), default_user, &mut servers);
    servers
}

fn load_servers() -> Result<Vec<Server>, String> {
    let path = ssh_config_path();
    let content = fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    Ok(parse_servers(&content, current_user().as_deref()))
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

fn run() -> io::Result<Option<String>> {
    let servers = match load_servers() {
        Ok(s) if !s.is_empty() => s,
        Ok(_) => {
            eprintln!("sshim: no hosts found in {}", ssh_config_path().display());
            eprintln!("help: add `Host <alias>` blocks to your ssh config");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("sshim: {}", e);
            eprintln!("help: sshim reads host aliases from ~/.ssh/config");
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
                        record_use(&name);
                        break Ok(Some(name));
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
    println!("CONFIG (~/.ssh/config):");
    println!("  reads standard ssh_config Host blocks");
    println!("  the picker lists each Host alias (wildcards like `Host *` are skipped)");
    println!("  HostName is shown as the address; User defaults to $USER");
    println!();
    println!("  example:");
    println!("    Host prod-web");
    println!("        HostName web1.example.com");
    println!("        User deploy");
    println!();
    println!("    Host bastion");
    println!("        HostName bastion.example.com");
    println!("        User ubuntu");
    println!();
    println!("  selecting a host execs `ssh <alias>`, so all of its");
    println!("  ssh_config options (Port, IdentityFile, ProxyJump, ...) apply");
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
        Ok(Some(name)) => {
            println!("Connecting to {}...", name);
            let err = Command::new("ssh").arg(&name).exec();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn names(servers: &[Server]) -> Vec<&str> {
        servers.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn parses_basic_block() {
        let cfg = "\
Host prod-web
    HostName web1.example.com
    User deploy
";
        let servers = parse_servers(cfg, Some("jason"));
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "prod-web");
        assert_eq!(servers[0].address, "web1.example.com");
        assert_eq!(servers[0].target(), "deploy@web1.example.com");
    }

    #[test]
    fn user_defaults_when_absent() {
        let cfg = "Host db\n    HostName 10.0.1.5\n";
        let servers = parse_servers(cfg, Some("jason"));
        assert_eq!(servers[0].target(), "jason@10.0.1.5");
    }

    #[test]
    fn address_falls_back_to_alias_without_hostname() {
        let cfg = "Host bastion\n    User ubuntu\n";
        let servers = parse_servers(cfg, None);
        assert_eq!(servers[0].address, "bastion");
        assert_eq!(servers[0].target(), "ubuntu@bastion");
    }

    #[test]
    fn skips_wildcard_and_negated_patterns() {
        let cfg = "\
Host *
    User root
Host real
    HostName r.example.com
Host !nope *.internal
    User x
";
        let servers = parse_servers(cfg, None);
        assert_eq!(names(&servers), vec!["real"]);
    }

    #[test]
    fn expands_multiple_aliases_in_one_host_line() {
        let cfg = "Host a b c\n    HostName shared.example.com\n";
        let servers = parse_servers(cfg, None);
        assert_eq!(names(&servers), vec!["a", "b", "c"]);
        assert!(servers.iter().all(|s| s.address == "shared.example.com"));
    }

    #[test]
    fn handles_equals_and_case_insensitive_keywords() {
        let cfg = "host=foo\n  HOSTNAME = f.example.com\n  user=bob\n";
        let servers = parse_servers(cfg, None);
        assert_eq!(servers[0].name, "foo");
        assert_eq!(servers[0].address, "f.example.com");
        assert_eq!(servers[0].target(), "bob@f.example.com");
    }

    #[test]
    fn match_block_stops_attribution() {
        let cfg = "\
Host keep
    HostName k.example.com
Match host *.example.com
    User shouldnotattach
";
        let servers = parse_servers(cfg, None);
        assert_eq!(names(&servers), vec!["keep"]);
        assert_eq!(servers[0].user, None);
    }

    #[test]
    fn ignores_comments_and_blank_lines() {
        let cfg = "\
# a comment
Host web

    HostName w.example.com
";
        let servers = parse_servers(cfg, None);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].address, "w.example.com");
    }
}
