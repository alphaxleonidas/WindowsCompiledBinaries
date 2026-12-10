use regex::Regex;
use reqwest::blocking::Client;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::exit;
use std::thread::sleep;
use std::time::Duration;

const RULES: &[(&str, &str)] = &[
    ("(®|™|©|℠)", ""),
    (r"\(\s*(19|20)[0-9]{2}\s*\)", ""),
    (r"\[\s*(19|20)[0-9]{2}\s*\]", ""),
    (r"(?i)\(\s*(demo|beta|playtest|test branch)\s*\)", ""),
    (r"(?i)\(\s*formerly [^)]*\)", ""),
    (r"(?i)\(\s*chapter[^)]*\)", ""),
    (r"(?i)\bpublic testing\b", ""),
    (r"(?i)\b(open|closed|tech) beta\b", ""),
    (r"(?i)\b(closed |open )?playtest\b", ""),
    (r"(?i)\b(beta|demo)\b", ""),
    (r"(?i)\bmultiplayer\b", ""),
    (
        r"(?i)(\s*(-|–|—|:))?\s*\bchapter\s+([0-9]+|[ivxl]+|one|two|three|four|five|six|seven|eight|nine|ten)\b\s*(:|-)?",
        "",
    ),
    (
        r#"(?i)(\s*(,|-|–|—|:))?\s*\b(ep|episode)\.?\s+([0-9]+|[ivxl]+|one|two|three|four|five|six|seven|eight|nine|ten)\b(\s*:\s*"[^"]*")?"#,
        "",
    ),
    (r"(?i)\bgame of the year( edition)?\b", ""),
    (r"(?i)\b(the )?complete edition\b", ""),
    (r"(?i)\benhanced( plus)? edition\b", ""),
    (r"(?i)\b([0-9]+(st|nd|rd|th) )?anniversary (edition|remaster(ed)?)\b", ""),
    (r"(?i)\bspacer.?s choice edition\b", ""),
    (
        r"(?i)\b(deluxe|definitive|gold|desktop|standard|special|collector.?s|ultimate|premium|premier) edition( pack)?\b",
        "",
    ),
    (r"(?i)[^\s]+\s+edition( pack)?\b", ""),
    (r"(?i)\bedition( pack)?\b", ""),
    (r"(?i)\bremaster(ed)?\b", ""),
    (r"(?i)\bprologue\b", ""),
    (r"\(\s*\)", ""),
    (r"\s+", " "),
    (r"\s+(:|,)", "${1}"),
    (r"^(\s|:|-|–|—|\|)+", ""),
    (r"(\s|:|,|-|–|—|\|)+$", ""),
];

fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    exit(1)
}

struct Parser {
    bullet: Regex,
    meta: Regex,
    steam: Regex,
    dlc: Regex,
    gog: Regex,
    redist: Regex,
    rules: Vec<(Regex, &'static str)>,
}

impl Parser {
    fn new() -> Self {
        let rx = |s: &str| Regex::new(s).expect("invalid regex");
        Parser {
            bullet: rx(r"^\s*(-|\*|[0-9]+\.)\s+(.*)$"),
            meta: rx(r"^(Steam root:|Found [0-9]+ Steam AppIDs|Reading local appinfo|AppIDs found:|Names found:|Unknown:)"),
            steam: rx(r"^(\[[0-9]+\]\s*)?\[([^\]]+)\]\s*(.*)$"),
            dlc: rx(r"(?i)(^|[^\p{L}\p{N}])dlc([^\p{L}\p{N}]|$)"),
            gog: rx(r"(?i)\s*\[(Not )?Installed\]\s*$"),
            redist: rx("[Rr]edistributable"),
            rules: RULES.iter().map(|(p, r)| (rx(p), *r)).collect(),
        }
    }

    fn parse(&self, line: &str) -> Option<String> {
        let line = line.trim_end_matches('\r');
        let mut name = self.bullet.captures(line)?[2].to_string();

        if self.meta.is_match(&name) {
            return None;
        }

        let steam = self
            .steam
            .captures(&name)
            .map(|c| (c[2].to_lowercase(), c[3].to_string()));
        if let Some((ty, rest)) = steam {
            if !matches!(ty.as_str(), "game" | "demo" | "beta") {
                return None;
            }
            name = rest;
        }

        if self.dlc.is_match(&name) {
            return None;
        }

        name = self.gog.replace(&name, "").into_owned();
        for (r, rep) in &self.rules {
            name = r.replace_all(&name, *rep).into_owned();
        }

        if self.redist.is_match(&name) {
            return None;
        }
        let name = name.replace('\'', "");
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

fn api_get(
    client: &Client,
    url: &str,
    query: &[(&str, &str)],
    id: &str,
    token: &str,
) -> Result<Value, String> {
    let r = client
        .get(url)
        .query(query)
        .header("Client-Id", id)
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .map_err(|e| e.to_string())?;
    let st = r.status();
    if !st.is_success() {
        return Err(format!("HTTP {}", st.as_u16()));
    }
    let t = r.text().map_err(|e| e.to_string())?;
    serde_json::from_str(&t).map_err(|e| e.to_string())
}

fn row(name: &str, streams: &str, viewers: &str) {
    println!("{:<30} | {:<16} | {:<15}", name, streams, viewers);
}

fn print_help() {
    println!(
        "game-stats.exe - Twitch stream/viewer counts for every game in a list.

USAGE:
  game-stats.exe [-n|--dry-run] [game-list-file]

  Default file: Documents\\game-list.md
  -n, --dry-run   Print the cleaned names that would be scanned. No
                  credentials or network needed.

Credentials (PowerShell):
  $env:TWITCH_CLIENT_ID = 'your_client_id'
  $env:TWITCH_CLIENT_SECRET = 'your_client_secret'"
    );
}

fn main() {
    let mut dry = false;
    let mut file: Option<PathBuf> = None;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "-n" | "--dry-run" => dry = true,
            "-h" | "--help" => {
                print_help();
                return;
            }
            _ => file = Some(PathBuf::from(a)),
        }
    }
    let path = file
        .or_else(|| dirs::document_dir().map(|d| d.join("game-list.md")))
        .unwrap_or_else(|| fail("Error: Could not determine the Documents folder."));

    let bytes = fs::read(&path).unwrap_or_else(|_| {
        fail(&format!("Error: Game list file '{}' not found.", path.display()))
    });
    let text = String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .to_string();

    let parser = Parser::new();
    let mut seen: HashSet<String> = HashSet::new();
    let names: Vec<String> = text
        .lines()
        .filter_map(|l| parser.parse(l))
        .filter(|n| seen.insert(n.to_lowercase()))
        .collect();

    if dry {
        for n in &names {
            println!("{n}");
        }
        return;
    }

    let id = std::env::var("TWITCH_CLIENT_ID").ok().filter(|s| !s.is_empty());
    let secret = std::env::var("TWITCH_CLIENT_SECRET").ok().filter(|s| !s.is_empty());
    let (Some(id), Some(secret)) = (id, secret) else {
        eprintln!("Error: Twitch credentials are not set.");
        eprintln!("Please set them before running (PowerShell):");
        eprintln!("  $env:TWITCH_CLIENT_ID = 'your_client_id'");
        eprintln!("  $env:TWITCH_CLIENT_SECRET = 'your_client_secret'");
        exit(1);
    };

    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|e| fail(&format!("Error: {e}")));

    println!("Authenticating with Twitch API...");
    let token = client
        .post("https://id.twitch.tv/oauth2/token")
        .form(&[
            ("client_id", id.as_str()),
            ("client_secret", secret.as_str()),
            ("grant_type", "client_credentials"),
        ])
        .send()
        .ok()
        .and_then(|r| r.text().ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["access_token"].as_str().map(String::from))
        .unwrap_or_else(|| fail("Error: Failed to obtain Twitch OAuth token. Check your credentials."));

    println!();
    row("Game Name", "Active Streams", "Total Viewers");
    println!(
        "{:<30}-+-{:<16}-+-{:<15}",
        "-".repeat(34),
        "-".repeat(18),
        "-".repeat(15)
    );

    for name in &names {
        let game = match api_get(
            &client,
            "https://api.twitch.tv/helix/games",
            &[("name", name.as_str())],
            &id,
            &token,
        ) {
            Ok(v) => v,
            Err(e) => {
                row(name, &format!("Error ({e})"), "-");
                continue;
            }
        };
        let Some(gid) = game["data"][0]["id"].as_str().map(String::from) else {
            row(name, "Not Found", "-");
            continue;
        };

        let streams = match api_get(
            &client,
            "https://api.twitch.tv/helix/streams",
            &[("game_id", gid.as_str()), ("first", "100")],
            &id,
            &token,
        ) {
            Ok(v) => v,
            Err(e) => {
                row(name, &format!("Error ({e})"), "-");
                continue;
            }
        };
        let (count, total) = match streams["data"].as_array() {
            Some(a) => (
                a.len(),
                a.iter().filter_map(|s| s["viewer_count"].as_u64()).sum::<u64>(),
            ),
            None => (0, 0),
        };
        row(name, &count.to_string(), &total.to_string());
        sleep(Duration::from_millis(200));
    }
}