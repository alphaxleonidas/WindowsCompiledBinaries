use regex::Regex;
use reqwest::blocking::Client;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::exit;
use std::time::Duration;

const API_URL: &str = "https://itchclaim.tmbpeter.com/api/active.json";

const NOT_GAME: &[&str] = &[
    "asset pack",
    "tileset",
    "sprite sheets?",
    "pixel art pack",
    "character pack",
    "character model",
    "pngtuber",
    "soundtrack",
    r"\bOST\b",
    "sound effects",
    "sound library",
    "sample pack",
    "music pack",
    "VST plugin",
    "FL Studio",
    "Blender source",
    "beginner.?s guide",
    "video tutorial",
    "tutorial series",
    "RPG Maker.*plugin",
    "Unity Editor Tools",
    "font pack",
    "TTF Font",
    "texture pack",
    "wallpaper pack",
    "Photoshop Textures",
    "software tool",
    "PC Optimizer",
    "FPS Booster",
    "PNGtuber model",
    "asset bundle",
    "UI kit",
    "soundscape",
    "modular presets",
    "preset pack",
    "3D model pack",
    "3D models for",
    "icon pack",
    "brush set",
    "video series",
    "sample library",
    "source files only",
];

fn fail(msg: &str) -> ! {
    eprintln!("{msg}");
    exit(1)
}

struct Cleaner {
    rules: Vec<Regex>,
    edge: Regex,
    spaces: Regex,
    not_game: Regex,
}

impl Cleaner {
    fn new() -> Self {
        let rx = |s: &str| Regex::new(s).expect("invalid regex");
        let paren = "demo|free demo|alpha|beta|pre[- ]?alpha|pre[- ]?beta|playtest|prototype|early access|early build|wip|work in progress|test build|development build|preview|prologue";
        let square = "demo|free demo|alpha|beta|pre[- ]?alpha|pre[- ]?beta|playtest|prototype|early access|wip|preview|prologue";
        let tail = "demo version|demo build|demo|playtest|pre[- ]?alpha|pre[- ]?beta|alpha test|beta test|alpha|beta|prototype|early access|work in progress|wip|test build";
        Cleaner {
            rules: vec![
                rx(r"(?i)\[\s*(100%\s*)?FREE\s*\]"),
                rx(r"(?i)\(\s*(100%\s*)?FREE\s*\)"),
                rx(r"(?i)\bNOW FREE\b"),
                rx(r"(?i)\b100% FREE\b"),
                rx(r"(?i)\bFREE TO DOWNLOAD\b"),
                rx(&format!(r"(?i)\s*[-–—:]?\s*\(\s*({paren})\s*\)")),
                rx(&format!(r"(?i)\s*[-–—:]?\s*\[\s*({square})\s*\]")),
                rx(&format!(r"(?i)\s*[-–—:]?\s*\b({tail})\s*$")),
            ],
            edge: rx(r"^\s+|\s+$"),
            spaces: rx(r"\s{2,}"),
            not_game: rx(&format!("(?i)({})", NOT_GAME.join("|"))),
        }
    }

    fn clean(&self, name: &str) -> Option<String> {
        let mut s = name.to_string();
        for r in &self.rules {
            s = r.replace_all(&s, "").into_owned();
        }
        let s = self.edge.replace_all(&s, "").into_owned();
        let s = self.spaces.replace_all(&s, " ").into_owned();
        if s.is_empty() || self.not_game.is_match(&s) {
            None
        } else {
            Some(s)
        }
    }
}

fn to_id(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| {
        v.as_f64()
            .filter(|f| *f >= 0.0 && f.fract() == 0.0)
            .map(|f| f as u64)
    })
}

fn candidate_dirs(over: Option<PathBuf>) -> Vec<PathBuf> {
    if let Some(p) = over {
        return vec![p];
    }
    let mut v: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if !v.contains(&p) {
            v.push(p);
        }
    };
    if let Some(d) = dirs::config_dir() {
        add(d.join("itchclaim").join("users"));
    }
    if let Some(d) = dirs::config_local_dir() {
        add(d.join("itchclaim").join("users"));
    }
    if let Some(h) = dirs::home_dir() {
        add(h.join(".config").join("itchclaim").join("users"));
    }
    v
}

fn find_sessions(list: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in list {
        let Ok(rd) = fs::read_dir(d) else { continue };
        let mut found: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("session-") && n.ends_with(".json"))
                        .unwrap_or(false)
            })
            .collect();
        found.sort();
        out.extend(found);
    }
    out
}

fn owned_ids(files: &[PathBuf]) -> BTreeSet<u64> {
    let mut ids = BTreeSet::new();
    for f in files {
        let parsed = fs::read_to_string(f)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
        let Some(arr) = parsed
            .as_ref()
            .and_then(|v| v.get("owned_games"))
            .and_then(|v| v.as_array())
        else {
            eprintln!("Warning: Skipping invalid session file: {}", f.display());
            continue;
        };
        ids.extend(arr.iter().filter_map(to_id));
    }
    ids
}

fn print_help() {
    println!(
        "itch-games.exe - List the itch.io games you own.

USAGE:
  itch-games.exe [--sessions DIR] [--out FILE]

  --sessions DIR   Folder holding session-*.json files.
                   Default: itchclaim\\users under %APPDATA%, %LOCALAPPDATA%
                   and %USERPROFILE%\\.config
  --out FILE       Output Markdown file. Default: itch-games.md in the
                   current directory."
    );
}

fn main() {
    let mut sessions: Option<PathBuf> = None;
    let mut out = PathBuf::from("itch-games.md");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "--sessions" => sessions = args.next().map(PathBuf::from),
            "--out" => {
                if let Some(v) = args.next() {
                    out = PathBuf::from(v);
                }
            }
            other => fail(&format!("Unknown option: {other}")),
        }
    }

    let searched = candidate_dirs(sessions);
    let files = find_sessions(&searched);
    if files.is_empty() {
        eprintln!("Error: No session files found. Searched:");
        for d in &searched {
            eprintln!("  {}", d.display());
        }
        exit(1);
    }

    println!("1. Collecting owned game IDs...");
    let ids = owned_ids(&files);
    if ids.is_empty() {
        fail("Error: No owned game IDs found.");
    }
    println!("Found {} unique game IDs.", ids.len());

    println!("2. Fetching game database...");
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_else(|e| fail(&format!("Error: {e}")));
    let text = client
        .get(API_URL)
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.text())
        .unwrap_or_else(|e| fail(&format!("Error: Failed to fetch API data. {e}")));
    let api: Value = serde_json::from_str(&text)
        .ok()
        .filter(|v: &Value| v.is_array())
        .unwrap_or_else(|| fail("Error: Invalid API response."));

    println!("3. Matching games...");
    let mut names: Vec<String> = Vec::new();
    for item in api.as_array().into_iter().flatten() {
        let Some(id) = item.get("id").and_then(to_id) else { continue };
        if !ids.contains(&id) {
            continue;
        }
        if let Some(n) = item.get("name").and_then(|n| n.as_str()) {
            names.extend(n.lines().map(String::from));
        }
    }
    if names.is_empty() {
        fail("Warning: No matching games found.");
    }

    println!("4. Filtering non-game products and cleaning names...");
    let cleaner = Cleaner::new();
    let mut cleaned: Vec<String> = names.iter().filter_map(|n| cleaner.clean(n)).collect();
    if cleaned.is_empty() {
        fail("Warning: No games remaining after filtering.");
    }
    cleaned.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    cleaned.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());

    let mut md = String::from("# My Itch.io Games\n\n");
    for n in &cleaned {
        md.push_str("- ");
        md.push_str(n);
        md.push('\n');
    }
    if let Err(e) = fs::write(&out, md) {
        fail(&format!("Error: Could not write {}: {e}", out.display()));
    }

    println!();
    println!("================================");
    println!("Successfully generated {}", out.display());
    println!("Unique game IDs: {}", ids.len());
    println!("Matched entries: {}", names.len());
    println!("Filtered entries: {}", names.len() - cleaned.len());
    println!("Remaining games: {}", cleaned.len());
    println!("================================");
}