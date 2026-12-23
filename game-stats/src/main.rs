use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::exit;
use std::thread::sleep;
use std::time::Duration;

const USAGE: &str = "game-stats -- show Twitch stream/viewer counts for every game in a list.

Usage:  game-stats [-n|--dry-run] [-o|--output file] [game-list-file]
  -n, --dry-run   only print the names that WOULD be scanned (no Twitch
                  credentials or network needed, nothing is saved)
  -o, --output    file to save the table to (refused if it is the input list)

Default list:   %USERPROFILE%\\Documents\\game-list.md
Default output: %USERPROFILE%\\Documents\\game-stats.md
Credentials:  TWITCH_CLIENT_ID and TWITCH_CLIENT_SECRET environment variables
";

const RULES: &[(&str, &str)] = &[
    (r"[®™©℠]", ""),
    (r"\(\s*(?:19|20)[0-9]{2}\s*\)", ""),
    (r"\[\s*(?:19|20)[0-9]{2}\s*\]", ""),
    (r"(?i)\(\s*(?:demo|beta|playtest|test branch)\s*\)", ""),
    (r"(?i)\(\s*formerly [^)]*\)", ""),
    (r"(?i)\(\s*chapter[^)]*\)", ""),
    (r"(?i)\bpublic testing\b", ""),
    (r"(?i)\b(?:open|closed|tech) beta\b", ""),
    (r"(?i)\b(?:closed |open )?playtest\b", ""),
    (r"(?i)\b(?:beta|demo)\b", ""),
    (r"(?i)\bmultiplayer\b", ""),
    (
        r"(?i)(?:\s*[\-–—:])?\s*\bchapter\s+(?:[0-9]+|[ivxl]+|one|two|three|four|five|six|seven|eight|nine|ten)\b\s*[\-:]?",
        "",
    ),
    (
        r#"(?i)(?:\s*[,\-–—:])?\s*\b(?:ep|episode)\.?\s+(?:[0-9]+|[ivxl]+|one|two|three|four|five|six|seven|eight|nine|ten)\b(?:\s*:\s*"[^"]*")?"#,
        "",
    ),
    (r"(?i)\bgame of the year(?: edition)?\b", ""),
    (r"(?i)\b(?:the )?complete edition\b", ""),
    (r"(?i)\benhanced(?: plus)? edition\b", ""),
    (
        r"(?i)\b(?:[0-9]+(?:st|nd|rd|th) )?anniversary (?:edition|remaster(?:ed)?)\b",
        "",
    ),
    (r"(?i)\bspacer.?s choice edition\b", ""),
    (
        r"(?i)\b(?:deluxe|definitive|gold|desktop|standard|special|collector.?s|ultimate|premium|premier) edition(?: pack)?\b",
        "",
    ),
    (r"(?i)\S+\s+edition(?: pack)?\b", ""),
    (r"(?i)\bedition(?: pack)?\b", ""),
    (r"(?i)\bremaster(?:ed)?\b", ""),
    (r"(?i)\bprologue\b", ""),
    (r"\(\s*\)", ""),
    (r"\s+", " "),
    (r"\s+([:,])", "${1}"),
    (r"^[\s:\-–—|]+", ""),
    (r"[\s:,\-–—|]+$", ""),
];

struct Parser {
    bullet: Regex,
    steam: Regex,
    dlc: Regex,
    installed: Regex,
    rules: Vec<(Regex, &'static str)>,
}

impl Parser {
    fn new() -> Self {
        let re = |p: &str| Regex::new(p).expect("invalid regex");
        Parser {
            bullet: re(r"^\s*(?:-|\*|[0-9]+\.)\s+(.*)$"),
            steam: re(r"^(?:\[[0-9]+\]\s*)?\[([^\]]+)\]\s*(.*)$"),
            dlc: re(r"(?i)(?:^|[^\p{L}\p{N}])dlc(?:[^\p{L}\p{N}]|$)"),
            installed: re(r"(?i)\s*\[(?:Not )?Installed\]\s*$"),
            rules: RULES.iter().map(|(p, r)| (re(*p), *r)).collect(),
        }
    }

    fn parse(&self, line: &str) -> Option<String> {
        let line = line.trim_end_matches('\r');
        let mut name = self.bullet.captures(line)?.get(1)?.as_str().to_string();

        let steam = self
            .steam
            .captures(&name)
            .map(|c| (c[1].to_lowercase(), c[2].to_string()));
        if let Some((kind, rest)) = steam {
            match kind.as_str() {
                "game" | "demo" | "beta" => {}
                _ => return None,
            }
            name = rest;
        }

        if self.dlc.is_match(&name) {
            return None;
        }

        name = self.installed.replace(&name, "").into_owned();

        for (re, rep) in &self.rules {
            name = re.replace_all(&name, *rep).into_owned();
        }

        if name.contains("Redistributable") || name.contains("redistributable") {
            return None;
        }

        name = name.replace('\'', "");
        if name.is_empty() {
            return None;
        }
        Some(name)
    }
}

fn collect_names(text: &str) -> Vec<String> {
    let parser = Parser::new();
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for line in text.lines() {
        if let Some(name) = parser.parse(line) {
            if seen.insert(name.to_lowercase()) {
                names.push(name);
            }
        }
    }
    names
}

fn read_text(path: &Path) -> std::io::Result<String> {
    let bytes = fs::read(path)?;
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn documents_dir() -> PathBuf {
    let home = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .unwrap_or_default();
    PathBuf::from(home).join("Documents")
}

fn default_game_file() -> PathBuf {
    documents_dir().join("game-list.md")
}

fn default_output_file() -> PathBuf {
    documents_dir().join("game-stats.md")
}

fn helix(
    agent: &ureq::Agent,
    client_id: &str,
    token: &str,
    path: &str,
    query: &[(&str, &str)],
) -> Option<Value> {
    let mut req = agent
        .get(&format!("https://api.twitch.tv/helix/{}", path))
        .set("Client-Id", client_id)
        .set("Authorization", &format!("Bearer {}", token));
    for (k, v) in query {
        req = req.query(k, v);
    }
    req.call().ok()?.into_json().ok()
}

struct Out {
    file: File,
    failed: bool,
}

impl Out {
    fn line(&mut self, text: &str) {
        println!("{}", text);
        if let Err(e) = writeln!(self.file, "{}", text) {
            if !self.failed {
                eprintln!("Warning: cannot write to the output file: {}", e);
                self.failed = true;
            }
        }
    }
}

fn row(out: &mut Out, a: &str, b: &str, c: &str) {
    out.line(&format!("{:<30} | {:<16} | {:<15}", a, b, c));
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn main() {
    let mut dry_run = false;
    let mut game_file: Option<PathBuf> = None;
    let mut output_file: Option<PathBuf> = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-n" | "--dry-run" => dry_run = true,
            "-o" | "--output" => match args.next() {
                Some(p) => output_file = Some(PathBuf::from(p)),
                None => {
                    eprintln!("Error: {} requires a file name.", arg);
                    exit(1);
                }
            },
            "-h" | "--help" => {
                print!("{}", USAGE);
                return;
            }
            _ => game_file = Some(PathBuf::from(&arg)),
        }
    }
    let game_file = game_file.unwrap_or_else(default_game_file);
    let output_file = output_file.unwrap_or_else(default_output_file);

    let text = match read_text(&game_file) {
        Ok(t) => t,
        Err(_) => {
            eprintln!("Error: Game list file '{}' not found.", game_file.display());
            exit(1);
        }
    };

    let names = collect_names(&text);

    if dry_run {
        for name in &names {
            println!("{}", name);
        }
        return;
    }

    if same_file(&game_file, &output_file) {
        eprintln!(
            "Error: output file '{}' is the input list. Use -o to choose another name.",
            output_file.display()
        );
        exit(1);
    }

    let client_id = env::var("TWITCH_CLIENT_ID").unwrap_or_default();
    let client_secret = env::var("TWITCH_CLIENT_SECRET").unwrap_or_default();
    if client_id.is_empty() || client_secret.is_empty() {
        eprintln!("Error: Twitch credentials are not set.");
        eprintln!("Please set them before running the program:");
        eprintln!("  PowerShell: $env:TWITCH_CLIENT_ID='your_client_id'");
        eprintln!("              $env:TWITCH_CLIENT_SECRET='your_client_secret'");
        eprintln!("  cmd.exe:    set TWITCH_CLIENT_ID=your_client_id");
        eprintln!("              set TWITCH_CLIENT_SECRET=your_client_secret");
        exit(1);
    }

    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .build();

    println!("Authenticating with Twitch API...");
    let token = agent
        .post("https://id.twitch.tv/oauth2/token")
        .send_form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("grant_type", "client_credentials"),
        ])
        .ok()
        .and_then(|r| r.into_json::<Value>().ok())
        .and_then(|v| v["access_token"].as_str().map(String::from));
    let token = match token {
        Some(t) if !t.is_empty() => t,
        _ => {
            eprintln!("Error: Failed to obtain Twitch OAuth token. Check your credentials.");
            exit(1);
        }
    };

    let file = match File::create(&output_file) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Error: cannot create '{}': {}", output_file.display(), e);
            exit(1);
        }
    };
    let mut out = Out { file, failed: false };

    println!();
    row(&mut out, "Game Name", "Active Streams", "Total Viewers");
    out.line(&format!(
        "{}-+-{}-+-{}",
        "-".repeat(30),
        "-".repeat(16),
        "-".repeat(15)
    ));

    for name in &names {
        sleep(Duration::from_millis(200));

        let game = match helix(&agent, &client_id, &token, "games", &[("name", name.as_str())]) {
            Some(v) => v,
            None => {
                row(&mut out, name, "Error", "-");
                continue;
            }
        };
        let game_id = match game["data"][0]["id"].as_str() {
            Some(id) => id.to_string(),
            None => {
                row(&mut out, name, "Not Found", "-");
                continue;
            }
        };

        let streams = match helix(
            &agent,
            &client_id,
            &token,
            "streams",
            &[("game_id", game_id.as_str()), ("first", "100")],
        ) {
            Some(v) => v,
            None => {
                row(&mut out, name, "Error", "-");
                continue;
            }
        };
        let data = streams["data"].as_array();
        let count = data.map_or(0, |d| d.len());
        let viewers: u64 = data.map_or(0, |d| {
            d.iter().filter_map(|s| s["viewer_count"].as_u64()).sum()
        });

        row(&mut out, name, &count.to_string(), &viewers.to_string());
    }

    println!();
    println!("Saved to {}", output_file.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r##"# Steam
 - [1272160] [Game] The Life and Suffering of Sir Brante
 - [123] [Demo] Cool Game Demo
 - [124] [Tool] Some Tool
 - [125] [Game] Alan Wake's American Nightmare™ Deluxe Edition
 - [126] [Game] Half-Life: Chapter 2
 - [127] [Game] Foo Bar Multiplayer Beta
 - [128] [Game] Thing (1999)
 - [129] [Game] Castlevania Anniversary Collection
 - [130] [Game] Demon's Souls Remastered
 - [131] [Game] Game DLC Pack
 - [132] [Game] Steam Linux Runtime Redistributable
 - [133] [Game] 3 out of 10, EP 1: "Welcome to the Game"
 - [134] [Game] Foo: Episode Two
 - [135] [Game] Foo Spacer's Choice Edition Pack
 - [136] [Game] Baldur's Gate 3 Game of the Year Edition
 - [137] [Game] Alpha Prologue
 - [138] [Game] Foo 25th Anniversary Edition
 - [139] [Game] Bar Cool Edition
 - [140] [Game] Alan wake's american nightmare
Epic
 - Alan Wake
 - Alan Wake
 * Control Ultimate Edition
 1. Hades (Demo)
 - Syberia [Not Installed]
 - Syberia 2 [Installed]
 - Foo (formerly Bar)
 - Foo (Chapter 3)
 - Foo – Chapter IV
 - Foo: CHAPTER One
 - Foo (Test branch)
 - Foo Closed Beta
 - Foo Public Testing
 - Foo Enhanced Plus Edition
 - Foo The Complete Edition
 - Foo Gold Edition
 - Foo Edition Pack
 - Foo Remastered
"##;

    #[test]
    fn matches_bash_dry_run_output() {
        let expected = vec![
            "The Life and Suffering of Sir Brante",
            "Cool Game",
            "Alan Wakes American Nightmare",
            "Half-Life",
            "Foo Bar",
            "Thing",
            "Castlevania Anniversary Collection",
            "Demons Souls",
            "3 out of 10",
            "Foo",
            "Foo Pack",
            "Baldurs Gate 3",
            "Alpha",
            "Bar",
            "Alan Wake",
            "Control",
            "Hades",
            "Syberia",
            "Syberia 2",
        ];
        assert_eq!(collect_names(LIST), expected);
    }

    #[test]
    fn crlf_lines_are_handled() {
        assert_eq!(
            collect_names(" - [1] [Game] Foo\r\n - Bar\r\n"),
            vec!["Foo", "Bar"]
        );
    }
}
