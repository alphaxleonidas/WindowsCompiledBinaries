use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;

const GAME_W: usize = 32;
const STREAMS_W: usize = 15;
const VIEWERS_W: usize = 15;

fn read_text(p: &Path) -> Option<String> {
    let b = fs::read(p).ok()?;
    if b.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = b[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&u));
    }
    Some(
        String::from_utf8_lossy(&b)
            .trim_start_matches('\u{feff}')
            .to_string(),
    )
}

fn norm(s: &str) -> String {
    let s = s.trim();
    let mut it = s.chars();
    let stripped = match (it.next(), it.next()) {
        (Some('-' | '*' | '+'), Some(c)) if c.is_whitespace() => s[1..].trim_start(),
        _ => s,
    };
    stripped.trim().to_lowercase()
}

fn print_separator() {
    println!(
        "{}+{}+{}",
        "-".repeat(GAME_W + 1),
        "-".repeat(STREAMS_W + 2),
        "-".repeat(VIEWERS_W + 1)
    );
}

fn print_row(game: &str, streams: &str, viewers: &str) {
    let chars: Vec<char> = game.chars().collect();
    for (i, part) in chars.chunks(GAME_W).enumerate() {
        let part: String = part.iter().collect();
        if i == 0 {
            println!(
                "{:<gw$} | {:>sw$} | {:>vw$}",
                part,
                streams,
                viewers,
                gw = GAME_W,
                sw = STREAMS_W,
                vw = VIEWERS_W
            );
        } else {
            println!(
                "{:<gw$} | {:>sw$} | {:>vw$}",
                part,
                "",
                "",
                gw = GAME_W,
                sw = STREAMS_W,
                vw = VIEWERS_W
            );
        }
    }
}

fn filter(text: &str, ex: &HashSet<String>) {
    for line in text.lines() {
        if line.contains("Game Name") {
            print_row("Game Name", "Active Streams", "Total Viewers");
            print_separator();
            continue;
        }
        if !line.is_empty() && line.chars().all(|c| matches!(c, '-' | '+' | '|' | ' ')) {
            continue;
        }
        let mut f = line.split('|');
        let game = f.next().unwrap_or("").trim();
        let streams = f.next().unwrap_or("").trim();
        let viewers = f.next().unwrap_or("").trim();
        if !streams.is_empty()
            && streams.bytes().all(|b| b.is_ascii_digit())
            && streams != "0"
            && !ex.contains(&norm(game))
        {
            print_row(game, streams, viewers);
        }
    }
}

fn search_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(c) = env::current_dir() {
        v.push(c);
    }
    if let Some(d) = dirs::document_dir() {
        v.push(d);
    }
    if let Some(h) = dirs::home_dir() {
        v.push(h);
    }
    v
}

fn find_md(list: &[PathBuf], want: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for d in list {
        let Ok(rd) = fs::read_dir(d) else { continue };
        let mut found: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| {
                        let n = n.to_lowercase();
                        n.ends_with(".md") && want(&n)
                    })
                    .unwrap_or(false)
            })
            .collect();
        found.sort();
        for p in found {
            let key = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if seen.insert(key) {
                out.push(p);
            }
        }
    }
    out
}

fn is_result(n: &str) -> bool {
    !n.contains("exclude")
        && (n.contains("game") || n.contains("itch"))
        && (n.contains("list") || n.contains("result"))
}

fn main() {
    let dirs_list = search_dirs();

    let exclude: Option<PathBuf> = match env::var("EXCLUDE").ok().filter(|s| !s.is_empty()) {
        Some(p) => Some(PathBuf::from(p)),
        None => find_md(&dirs_list, |n| n.starts_with("exclude"))
            .into_iter()
            .next(),
    };

    let mut files: Vec<PathBuf> = Vec::new();
    for a in env::args().skip(1) {
        let p = PathBuf::from(a);
        if p.is_dir() {
            files.extend(find_md(&[p], is_result));
        } else {
            if !p.is_file() {
                eprintln!("Not found: {}", p.display());
                exit(1);
            }
            files.push(p);
        }
    }

    if files.is_empty() {
        files = find_md(&dirs_list, is_result);
        if files.is_empty() {
            eprintln!("No result files found. Searched:");
            for d in &dirs_list {
                eprintln!("  {}", d.display());
            }
            eprintln!("Pass file or folder paths as arguments.");
            exit(1);
        }
        eprintln!("Using:");
        for f in &files {
            eprintln!("  {}", f.display());
        }
    }

    let mut ex: HashSet<String> = HashSet::new();
    match exclude.as_ref().and_then(|p| read_text(p)) {
        Some(t) => {
            for l in t.lines() {
                let n = norm(l);
                if !n.is_empty() {
                    ex.insert(n);
                }
            }
        }
        None => eprintln!("Warning: no exclude file found, nothing excluded"),
    }

    for f in &files {
        let name = f
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        println!("== {name} ==");
        match read_text(f) {
            Some(t) => filter(&t, &ex),
            None => eprintln!("Could not read: {}", f.display()),
        }
        println!();
    }
}