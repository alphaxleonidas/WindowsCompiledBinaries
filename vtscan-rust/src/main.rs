use reqwest::blocking::{multipart, Client};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;
use walkdir::WalkDir;

const VT: &str = "https://www.virustotal.com/api/v3";
const MAX_UPLOAD: u64 = 650 * 1024 * 1024;
const DIRECT_LIMIT: u64 = 32 * 1024 * 1024;
const PAUSE_AFTER: u32 = 20;
const IND: &str = "      ";

static LOG: Mutex<Option<File>> = Mutex::new(None);

fn emit(s: &str) {
    eprintln!("{s}");
    if let Ok(mut g) = LOG.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{s}");
        }
    }
}

macro_rules! say {
    ($($a:tt)*) => { emit(&format!($($a)*)) };
}

fn ask(prompt: &str) -> String {
    eprint!("{prompt}");
    let _ = io::stderr().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    let s = s.trim().to_string();
    if let Ok(mut g) = LOG.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{prompt}{s}");
        }
    }
    s
}

fn yn(prompt: &str, default: bool) -> bool {
    let hint = if default { "Y/n" } else { "y/N" };
    let a = ask(&format!("{prompt} ({hint}): "));
    if a.is_empty() {
        default
    } else {
        a.eq_ignore_ascii_case("y")
    }
}

#[derive(Clone)]
struct Cfg {
    scan: bool,
    upload_missing: bool,
    live: bool,
    batch: bool,
    large: bool,
    notify: bool,
    behavior: bool,
    skip: bool,
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg {
            scan: false,
            upload_missing: false,
            live: false,
            batch: false,
            large: true,
            notify: false,
            behavior: false,
            skip: false,
        }
    }
}

fn config_dir() -> PathBuf {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".vtscan")
}

fn load_cfg(path: &Path, c: &mut Cfg) {
    let Ok(text) = fs::read_to_string(path) else { return };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim() == "true";
        match k.trim() {
            "CFG_OPEN_BROWSER_SCAN" => c.scan = v,
            "CFG_UPLOAD_MISSING" => c.upload_missing = v,
            "CFG_OPEN_BROWSER_UPLOAD_LIVE" => c.live = v,
            "CFG_OPEN_BROWSER_UPLOAD_BATCH" => c.batch = v,
            "CFG_ALLOW_LARGE_UPLOADS" => c.large = v,
            "CFG_NOTIFY" => c.notify = v,
            "CFG_BEHAVIOR" => c.behavior = v,
            "CFG_SKIP_PROMPTS" => c.skip = v,
            _ => {}
        }
    }
}

fn write_cfg(path: &Path, c: &Cfg) {
    let text = format!(
        "# vt-scan config - generated {}\nCFG_OPEN_BROWSER_SCAN={}\nCFG_UPLOAD_MISSING={}\nCFG_OPEN_BROWSER_UPLOAD_LIVE={}\nCFG_OPEN_BROWSER_UPLOAD_BATCH={}\nCFG_ALLOW_LARGE_UPLOADS={}\nCFG_NOTIFY={}\nCFG_BEHAVIOR={}\nCFG_SKIP_PROMPTS={}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        c.scan, c.upload_missing, c.live, c.batch, c.large, c.notify, c.behavior, c.skip
    );
    match fs::write(path, text) {
        Ok(_) => say!("Saved settings to {}", path.display()),
        Err(e) => say!("Could not save settings: {e}"),
    }
}

fn run_prompts(c: &mut Cfg) {
    c.upload_missing = yn("Upload files with no VirusTotal report as they're found", c.upload_missing);
    c.live = yn("Open uploaded files' report in the browser (on-the-fly uploads)", c.live);
    c.scan = yn("Open reports in browser during the scan", c.scan);
    c.large = yn("Allow uploading large files (>32MB, needs VirusTotal's slower upload path)", c.large);
    c.notify = yn("Show a desktop notification after each successful upload", c.notify);
    c.behavior = yn("Show sandbox behavior analysis for each file (+2 API requests per file)", c.behavior);
}

fn slot_label(slot: usize) -> &'static str {
    match slot {
        1 => "primary",
        2 => "secondary",
        3 => "tertiary",
        _ => "quaternary",
    }
}

fn save_key(dir: &Path, slot: usize) {
    let label = slot_label(slot);
    let key = ask(&format!("Enter your {label} VirusTotal API key: "));
    if key.is_empty() {
        eprintln!("Error: API key cannot be empty.");
        std::process::exit(1);
    }
    let file = dir.join(format!("api_key{slot}"));
    if let Err(e) = fs::write(&file, key) {
        eprintln!("Could not write {}: {e}", file.display());
        std::process::exit(1);
    }
    println!("{label} API key saved to {}", file.display());
}

fn load_keys(dir: &Path) -> Vec<String> {
    let read = || -> Vec<String> {
        (1..=4)
            .filter_map(|i| fs::read_to_string(dir.join(format!("api_key{i}"))).ok())
            .map(|s| s.chars().filter(|c| c.is_ascii_graphic()).collect::<String>())
                        .filter(|s| !s.is_empty())
            .collect()
    };
    let mut keys = read();
    if keys.is_empty() {
        eprintln!("No API key found. Let's set up your VirusTotal API key(s).");
        save_key(dir, 1);
        let prompts = [
            "Add a secondary API key now (used automatically if the primary gets rate-limited)?",
            "Add a tertiary API key as well (used if both primary and secondary are rate-limited)?",
            "Add a quaternary API key too (used if all three others are rate-limited)?",
        ];
        for (i, p) in prompts.iter().enumerate() {
            if !yn(p, false) {
                break;
            }
            save_key(dir, i + 2);
        }
        keys = read();
    }
    keys
}

fn clean_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(r) => PathBuf::from(r),
        None => p,
    }
}

fn file_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file:///");
    for b in s.trim_start_matches('/').bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'/' | b'_' | b'-' | b':' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn dir_uri(p: &Path) -> String {
    format!("{}/", file_uri(p))
}

fn sha256_file(p: &Path) -> io::Result<String> {
    let mut f = File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{:02x}", b)).collect())
}

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or(Value::Null)
}

type Stats = [(&'static str, u64); 5];

fn extract_stats(v: &Value) -> Stats {
    let s = &v["data"]["attributes"]["last_analysis_stats"];
    let g = |k: &str| s[k].as_u64().unwrap_or(0);
    [
        ("malicious", g("malicious")),
        ("suspicious", g("suspicious")),
        ("undetected", g("undetected")),
        ("harmless", g("harmless")),
        ("timeout", g("timeout")),
    ]
}

fn print_stats(st: &Stats) {
    say!("   📊 Stats:");
    for (k, n) in st {
        let icon = match *k {
            "malicious" => "☠️",
            "suspicious" => "⚠️",
            "undetected" => "✅",
            "harmless" => "😇",
            _ => "⏰",
        };
        say!("{IND}{icon} {k}: {n}");
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for w in text.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push("?".into());
    }
    lines
}

fn jstr(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        o => o.to_string(),
    }
}

fn or_q(s: String) -> String {
    if s.is_empty() {
        "?".into()
    } else {
        s
    }
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

fn sev(v: &Value) -> String {
    match v.as_str() {
        Some(s) if !s.is_empty() => s.to_uppercase(),
        _ => "UNKNOWN".into(),
    }
}

fn order(s: &str) -> usize {
    match s {
        "CRITICAL" => 0,
        "HIGH" => 1,
        "MEDIUM" => 2,
        "LOW" => 3,
        "INFO" => 4,
        _ => 5,
    }
}

fn emoji(s: &str) -> &'static str {
    match s {
        "CRITICAL" | "HIGH" => "🔴",
        "MEDIUM" => "🟠",
        "LOW" => "🟡",
        "INFO" => "🔵",
        _ => "⚪",
    }
}

fn badge(s: &str) -> String {
    format!("{} {:<6}", emoji(s), s)
}

fn sev_line(vals: &[String]) -> String {
    let mut m: BTreeMap<(usize, String), usize> = BTreeMap::new();
    for v in vals {
        *m.entry((order(v), v.clone())).or_insert(0) += 1;
    }
    m.iter()
        .map(|((_, k), c)| format!("{} {} {}", emoji(k), c, k))
        .collect::<Vec<_>>()
        .join("   ")
}

fn row(label: &str, text: &str) {
    say!("{IND}{label:<12} {text}");
}

fn item(s: &str, text: &str) {
    let l = wrap(text, 86);
    say!("{IND}   {}  {}", badge(s), l[0]);
    for x in &l[1..] {
        say!("{IND}   {}{}", " ".repeat(11), x);
    }
}

fn more(n: usize, what: &str) {
    if n > 0 {
        say!("{IND}   … and {n} more{what} (see the full report)");
    }
}

fn verdict_badge(v: &str) -> String {
    let u = v.to_uppercase();
    if u == "CLEAN" || u == "HARMLESS" {
        format!("🟢 {v}")
    } else if u.starts_with("UNKNOWN") {
        format!("⚪ {v}")
    } else {
        format!("🔴 {v}")
    }
}

fn technique_lines(techs: &BTreeMap<String, String>, names: &BTreeMap<String, String>) -> Vec<String> {
    let ids: Vec<&String> = techs.keys().collect();
    let mut out = Vec::new();
    for tid in &ids {
        if tid.contains('.') {
            let parent = tid.split('.').next().unwrap_or("");
            match names.get(parent) {
                Some(p) => out.push(format!("{} › {}", p, techs[*tid])),
                None => out.push(techs[*tid].clone()),
            }
        } else if ids.iter().any(|o| o.starts_with(&format!("{}.", tid))) {
            continue;
        } else {
            out.push(techs[*tid].clone());
        }
    }
    out
}

fn render_behavior(summary: &Value, mitre: &Value) {
    let data = &summary["data"];
    let d = if data["attributes"].is_object() { &data["attributes"] } else { data };

    let mut tactics: BTreeMap<String, (String, BTreeMap<String, String>)> = BTreeMap::new();
    let mut tech_names: BTreeMap<String, String> = BTreeMap::new();
    let mut all_sigs: BTreeSet<(usize, String, String)> = BTreeSet::new();
    let mut sandboxes: BTreeSet<String> = BTreeSet::new();

    if let Some(obj) = mitre["data"].as_object() {
        for (name, body) in obj {
            sandboxes.insert(name.clone());
            if !body.is_object() {
                continue;
            }
            for t in arr(&body["tactics"]) {
                if !t.is_object() {
                    continue;
                }
                let entry = tactics
                    .entry(or_q(jstr(t, "id")))
                    .or_insert((or_q(jstr(t, "name")), BTreeMap::new()));
                for q in arr(&t["techniques"]) {
                    if !q.is_object() {
                        continue;
                    }
                    let qid = or_q(jstr(q, "id"));
                    let qname = {
                        let n = jstr(q, "name");
                        if n.is_empty() { qid.clone() } else { n }
                    };
                    entry.1.insert(qid.clone(), qname.clone());
                    tech_names.insert(qid, qname);
                    for sg in arr(&q["signatures"]) {
                        let s = sev(&sg["severity"]);
                        all_sigs.insert((order(&s), s, jstr(sg, "description")));
                    }
                }
            }
        }
    }

    let verdicts: BTreeSet<String> = arr(&d["verdicts"])
        .iter()
        .map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))
        .collect();
    let conf = d["verdict_confidence"].as_i64();

    let ids_src = if !arr(&d["ids_alerts"]).is_empty() { &d["ids_alerts"] } else { &d["ids_results"] };
    let mut ids: BTreeMap<(String, String), &Value> = BTreeMap::new();
    for a in arr(ids_src) {
        if a.is_object() {
            ids.insert((jstr(a, "rule_id"), jstr(a, "rule_msg")), a);
        }
    }
    let mut sigma: BTreeMap<(String, String), &Value> = BTreeMap::new();
    for r in arr(&d["sigma_analysis_results"]) {
        if r.is_object() {
            sigma.insert((jstr(r, "rule_id"), jstr(r, "rule_title")), r);
        }
    }
    let mut dropped: BTreeMap<(String, String), &Value> = BTreeMap::new();
    for f in arr(&d["files_dropped"]) {
        if f.is_object() {
            dropped.insert((jstr(f, "path"), jstr(f, "sha256")), f);
        }
    }
    let mut ip_traffic: BTreeMap<(String, String, String), &Value> = BTreeMap::new();
    for t in arr(&d["ip_traffic"]) {
        if t.is_object() {
            ip_traffic.insert(
                (jstr(t, "transport_layer_protocol"), jstr(t, "destination_ip"), jstr(t, "destination_port")),
                t,
            );
        }
    }
    let dns = arr(&d["dns_lookups"]);
    let http = arr(&d["http_conversations"]);

    let mut not_found: Vec<&str> = Vec::new();

    if sandboxes.is_empty() {
        say!("   🧪 Behavior");
    } else {
        say!("   🧪 Behavior ({})", sandboxes.iter().cloned().collect::<Vec<_>>().join(", "));
    }

    if !verdicts.is_empty() {
        let mut det = verdicts.iter().map(|v| verdict_badge(v)).collect::<Vec<_>>().join(" · ");
        if let Some(c) = conf {
            det.push_str(&format!("  ({c}% confidence)"));
        }
        row("Detections", &det);
    } else {
        not_found.push("Detections");
    }

    if !all_sigs.is_empty() {
        let sevs: Vec<String> = all_sigs.iter().map(|x| x.1.clone()).collect();
        row("Signatures", &sev_line(&sevs));
        let mut shown = 0;
        let mut hidden = 0;
        for (_, s, desc) in &all_sigs {
            if s == "INFO" {
                if shown >= 3 {
                    hidden += 1;
                    continue;
                }
                shown += 1;
            }
            item(s, desc);
        }
        more(hidden, " INFO");
    } else {
        not_found.push("Signatures");
    }

    if !ids.is_empty() {
        let sevs: Vec<String> = ids.values().map(|a| sev(&a["alert_severity"])).collect();
        row("IDS rules", &format!("{}   {}", ids.len(), sev_line(&sevs)));
        let mut items: Vec<&&Value> = ids.values().collect();
        items.sort_by_key(|a| order(&sev(&a["alert_severity"])));
        for a in items.iter().take(5) {
            item(&sev(&a["alert_severity"]), &jstr(a, "rule_msg"));
        }
        more(items.len().saturating_sub(5), "");
    } else {
        not_found.push("IDS rules");
    }

    if !sigma.is_empty() {
        let sevs: Vec<String> = sigma.values().map(|r| sev(&r["rule_level"])).collect();
        row("Sigma rules", &format!("{}   {}", sigma.len(), sev_line(&sevs)));
        let mut items: Vec<&&Value> = sigma.values().collect();
        items.sort_by_key(|r| order(&sev(&r["rule_level"])));
        for r in items.iter().take(5) {
            item(&sev(&r["rule_level"]), &jstr(r, "rule_title"));
        }
        more(items.len().saturating_sub(5), "");
    } else {
        not_found.push("Sigma rules");
    }

    if !dropped.is_empty() {
        row("Dropped", &format!("{} file{}", dropped.len(), if dropped.len() == 1 { "" } else { "s" }));
        let items: Vec<&&Value> = dropped.values().collect();
        for f in items.iter().take(5) {
            let p = or_q(jstr(f, "path"));
            let sh = jstr(f, "sha256");
            if sh.is_empty() {
                say!("{IND}   {p}");
            } else {
                say!("{IND}   {p}  (sha256 {}…)", sh.chars().take(12).collect::<String>());
            }
        }
        more(items.len().saturating_sub(5), "");
    } else {
        not_found.push("Dropped files");
    }

    let mut net: Vec<String> = Vec::new();
    for ((proto, ip, port), _) in &ip_traffic {
        net.push(format!("{} {}:{}", or_q(proto.to_lowercase()), or_q(ip.clone()), or_q(port.clone())));
    }
    for q in dns {
        if q.is_object() {
            let ips = arr(&q["resolved_ips"])
                .iter()
                .map(|i| i.as_str().map(String::from).unwrap_or_else(|| i.to_string()))
                .collect::<Vec<_>>()
                .join(", ");
            let host = or_q(jstr(q, "hostname"));
            if ips.is_empty() {
                net.push(format!("dns {host}"));
            } else {
                net.push(format!("dns {host} → {ips}"));
            }
        } else {
            net.push(format!("dns {}", q.as_str().unwrap_or("?")));
        }
    }
    for h in http {
        if h.is_object() {
            let code = jstr(h, "response_status_code");
            let suffix = if code.is_empty() { String::new() } else { format!(" [{code}]") };
            net.push(format!("{} {}{}", or_q(jstr(h, "request_method")), or_q(jstr(h, "url")), suffix));
        } else {
            net.push(format!("http {}", h.as_str().unwrap_or("?")));
        }
    }
    if !net.is_empty() {
        row("Network", &format!("{} IP · {} DNS · {} HTTP", ip_traffic.len(), dns.len(), http.len()));
        for l in net.iter().take(5) {
            say!("{IND}   {l}");
        }
        more(net.len().saturating_sub(5), "");
    } else {
        not_found.push("Network comms");
    }

    if !tactics.is_empty() {
        row("ATT&CK", &format!("{} tactic{}", tactics.len(), if tactics.len() == 1 { "" } else { "s" }));
        let w = tactics.values().map(|t| t.0.chars().count()).max().unwrap_or(0);
        for (_, (name, techs)) in &tactics {
            let mut lines = technique_lines(techs, &tech_names);
            if lines.is_empty() {
                lines.push("-".into());
            }
            say!("{IND}   {:<w$}  {}", name, lines[0], w = w);
            for l in &lines[1..] {
                say!("{IND}   {:<w$}  {}", "", l, w = w);
            }
        }
    } else {
        not_found.push("ATT&CK");
    }

    if !not_found.is_empty() {
        row("Not found", &not_found.join(" · "));
    }
}

struct Uploaded {
    path: PathBuf,
    sha: String,
    dir: PathBuf,
    base: String,
}

struct Malware {
    path: PathBuf,
    sha: String,
    stats: Stats,
    url: String,
    dir: PathBuf,
    base: String,
}

struct App {
    client: Client,
    keys: Vec<String>,
    idx: usize,
    cfg: Cfg,
    tab_count: u32,
    missing: Vec<PathBuf>,
    report_urls: Vec<String>,
    uploaded: Vec<Uploaded>,
    malware: Vec<Malware>,
    behavior_unavailable: bool,
}

impl App {
    fn rotate(&mut self) -> bool {
        if self.idx + 1 < self.keys.len() {
            self.idx += 1;
            say!("   🔑 Current key rate-limited - switching to backup key #{}.", self.idx + 1);
            true
        } else {
            false
        }
    }

    fn request(&mut self, method: &str, url: &str, file: Option<&Path>) -> (u16, String) {
        let mut rounds = 0;
        loop {
            let key = self.keys[self.idx].clone();
            let mut rb = if method == "POST" { self.client.post(url) } else { self.client.get(url) };
            rb = rb.header("x-apikey", key);
            if let Some(p) = file {
                match multipart::Form::new().file("file", p) {
                    Ok(form) => rb = rb.multipart(form),
                    Err(e) => {
                        say!("   ❌ Could not read file for upload: {e}");
                        return (0, String::new());
                    }
                }
            }
            let (code, body) = match rb.send() {
                Ok(r) => {
                    let c = r.status().as_u16();
                    (c, r.text().unwrap_or_default())
                }
                Err(e) => {
                                        let mut msg = e.to_string();
                    let mut src = e.source();
                    while let Some(s) = src {
                        msg.push_str(&format!(": {s}"));
                        src = s.source();
                    }
                    say!("   ❌ Network error: {msg}");
                    (0, String::new())
                }
            };
            if code == 429 {
                if self.rotate() {
                    continue;
                }
                rounds += 1;
                if rounds >= 3 {
                    say!("   ⏳ Still rate-limited on every key after {rounds} attempt(s). Giving up on this request.");
                    return (code, body);
                }
                say!("   ⏳ All API keys are rate-limited. Waiting 60 seconds before retrying...");
                sleep(Duration::from_secs(60));
                self.idx = 0;
                continue;
            }
            return (code, body);
        }
    }

    fn print_behavior(&mut self, sha: &str) {
        if !self.cfg.behavior || self.behavior_unavailable {
            return;
        }
        let (code, body) = self.request("GET", &format!("{VT}/files/{sha}/behaviour_summary"), None);
        match code {
            200 => {}
            404 => {
                say!("   🧪 Behavior: no sandbox reports for this file (not executable, or not analyzed yet).");
                return;
            }
            401 | 403 => {
                say!("   🧪 Behavior: this API key can't read behavior data (HTTP {code}) - skipping it for the rest of this run.");
                self.behavior_unavailable = true;
                return;
            }
            _ => {
                say!("   🧪 Behavior: unexpected HTTP {code} - skipping.");
                return;
            }
        }
        let summary = parse(&body);
        let (c2, b2) = self.request("GET", &format!("{VT}/files/{sha}/behaviour_mitre_trees"), None);
        let mitre = if c2 == 200 { parse(&b2) } else { Value::Null };
        render_behavior(&summary, &mitre);
    }

    fn upload_file(&mut self, file: &Path, sha: Option<String>, open_flag: bool) {
        let sha = match sha {
            Some(s) => s,
            None => match sha256_file(file) {
                Ok(s) => s,
                Err(_) => {
                    say!("   ⚠️  Could not compute hash for '{}' - skipping upload.", file.display());
                    return;
                }
            },
        };
        let size = match fs::metadata(file) {
            Ok(m) => m.len(),
            Err(_) => {
                say!("   ⚠️  Could not determine file size for '{}' - skipping.", file.display());
                return;
            }
        };
        let name = file.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if size > MAX_UPLOAD {
            say!("   ⚠️  File too large ({}MB) - VirusTotal's hard limit is 650MB. Skipping upload.", size / 1024 / 1024);
            return;
        }
        if size > DIRECT_LIMIT && !self.cfg.large {
            say!("   ⚠️  Skipping upload of '{name}' ({}MB) - large-file uploads are disabled.", size / 1024 / 1024);
            say!("      Re-run with --allow-large-uploads (or change it in --write-config) to allow this.");
            return;
        }

        let (code, body);
        if size <= DIRECT_LIMIT {
            say!("   ⬆️  Uploading (direct): {name}");
            let r = self.request("POST", &format!("{VT}/files"), Some(file));
            code = r.0;
            body = r.1;
        } else {
            say!("   ⬆️  Uploading (large file via upload_url): {name}");
            let (c, b) = self.request("GET", &format!("{VT}/files/upload_url"), None);
            if c != 200 {
                say!("   ❌ Failed to get an upload URL (HTTP {c}).");
                return;
            }
            let upload_url = parse(&b)["data"].as_str().unwrap_or("").to_string();
            if upload_url.is_empty() {
                say!("   ❌ Could not extract the upload URL from VirusTotal's response.");
                return;
            }
            let r = self.request("POST", &upload_url, Some(file));
            code = r.0;
            body = r.1;
        }

        match code {
            200 => {
                let url = format!("https://www.virustotal.com/gui/file/{sha}");
                say!("   ✅ Upload successful: {url}");
                let abs = clean_path(fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf()));
                self.uploaded.push(Uploaded {
                    dir: abs.parent().map(Path::to_path_buf).unwrap_or_default(),
                    base: name.clone(),
                    path: abs,
                    sha,
                });
                if open_flag {
                    say!("   Opening upload result page...");
                    let _ = open::that(&url);
                }
                if self.cfg.notify {
                    let _ = notify_rust::Notification::new()
                        .summary("VirusTotal Upload")
                        .body(&format!("Uploaded: {name}"))
                        .show();
                }
            }
            413 => say!("   ❌ Upload failed: file too large (413). VirusTotal's limit is 650MB."),
            303 => {
                say!("   ❌ Upload failed (HTTP 303 - unexpected redirect). If this keeps happening the upload_url");
                say!("      VirusTotal issued may have expired mid-transfer for a very large/slow upload; try again.");
            }
            _ => {
                say!("   ❌ Upload failed (HTTP {code}).");
                if !body.is_empty() {
                    say!("{body}");
                }
            }
        }
    }

    fn record_malware(&mut self, path: &Path, sha: &str, st: Stats, url: &str, dir: &Path, base: &str) {
        if st[0].1 > 0 || st[1].1 > 0 {
            self.malware.push(Malware {
                path: path.to_path_buf(),
                sha: sha.to_string(),
                stats: st,
                url: url.to_string(),
                dir: dir.to_path_buf(),
                base: base.to_string(),
            });
        }
    }

    fn print_uploaded_result(&mut self, i: usize) -> Option<String> {
        let (path, sha, dir, base) = {
            let u = &self.uploaded[i];
            (u.path.clone(), u.sha.clone(), u.dir.clone(), u.base.clone())
        };
        let (code, body) = self.request("GET", &format!("{VT}/files/{sha}"), None);
        say!("➜ Processing: {}", path.display());
        say!("   SHA256: {sha}");
        let mut result = None;
        if code == 200 {
            let st = extract_stats(&parse(&body));
            let url = format!("https://www.virustotal.com/gui/file/{sha}");
            print_stats(&st);
            say!("   🔗 Report: {url}");
            self.print_behavior(&sha);
            say!("   📂 Open Folder: {}", dir_uri(&dir));
            say!("   📄 File: {base}");
            self.record_malware(&path, &sha, st, &url, &dir, &base);
            result = Some(url);
        } else {
            say!("   ⏳ No results yet (HTTP {code}) - VirusTotal may still be analyzing this upload.");
            say!("   📂 Open Folder: {}", dir_uri(&dir));
            say!("   📄 File: {base}");
        }
        say!("");
        result
    }

    fn process_file(&mut self, file: &Path) {
        let sha = match sha256_file(file) {
            Ok(s) => s,
            Err(_) => {
                say!("⚠️  Could not compute hash for '{}' - skipping.", file.display());
                return;
            }
        };
        let abs = clean_path(fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf()));
        let dir = abs.parent().map(Path::to_path_buf).unwrap_or_default();
        let base = abs.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();

        say!("➜ Processing: {}", abs.display());
        say!("   SHA256: {sha}");

        let (code, body) = self.request("GET", &format!("{VT}/files/{sha}"), None);
        match code {
            200 => {
                let url = format!("https://www.virustotal.com/gui/file/{sha}");
                self.report_urls.push(url.clone());
                let st = extract_stats(&parse(&body));
                print_stats(&st);
                say!("   🔗 Report: {url}");
                self.print_behavior(&sha);
                self.record_malware(&abs, &sha, st, &url, &dir, &base);

                if self.cfg.scan {
                    say!("   Opening browser tab in background...");
                    let _ = open::that(&url);
                    self.tab_count += 1;
                } else {
                    say!("   (Browser opening disabled)");
                }
                say!("   📂 Open Folder: {}", dir_uri(&dir));
                say!("   📄 File: {base}");

                if self.cfg.scan && self.tab_count % PAUSE_AFTER == 0 {
                    if !yn(&format!("Opened {} tabs. Continue opening?", self.tab_count), true) {
                        self.cfg.scan = false;
                        say!("   🔒 Further browser opening disabled.");
                    }
                }
            }
            404 => {
                say!("   ❌ No report found for this hash.");
                say!("   📂 Open Folder: {}", dir_uri(&dir));
                say!("   📄 File: {base}");
                if self.cfg.upload_missing {
                    let live = self.cfg.live;
                    self.upload_file(&abs, Some(sha), live);
                } else {
                    say!("   💡 Will be offered for upload at the end of the scan.");
                    self.missing.push(abs);
                }
            }
            _ => {
                say!("   ⚠️  Unexpected HTTP status {code} - check your API key(s) or network.");
                say!("   📂 Open Folder: {}", dir_uri(&dir));
                say!("   📄 File: {base}");
            }
        }
    }
}

fn print_help() {
    println!(
        "vt-scan.exe - Scan files with VirusTotal.

USAGE:
  vt-scan.exe [OPTIONS] [FILE...]

  With no FILE arguments the current directory is scanned. Drag files or
  folders onto the exe, or put a shortcut to it in shell:sendto.

OPTIONS:
  -h, --help              Show this help and exit.
  --reset-key             (Re)enter the primary API key.
  --reset-key2            (Re)enter the secondary API key.
  --reset-key3            (Re)enter the tertiary API key.
  --reset-key4            (Re)enter the quaternary API key.
  --write-config, --config
                          Ask every setting, save to config, then exit.
  --use-config            Skip setting prompts, use saved config.
  --ask                   Always show setting prompts.
  --allow-large-uploads   Allow the >32MB upload path.
  --no-large-uploads      Skip files needing the >32MB upload path.
  --notify / --no-notify  Toggle desktop notifications after uploads.
  --behavior              Show sandbox behavior analysis (+2 API requests/file).
  --no-behavior           Don't show behavior analysis.

CONFIG & LOGS:
  Settings: %USERPROFILE%\\.vtscan\\config
  Logs:     %USERPROFILE%\\.vtscan\\logs\\"
    );
}

fn main() {
    let dir = config_dir();
    let log_dir = dir.join("logs");
    let _ = fs::create_dir_all(&log_dir);
    let cfg_path = dir.join("config");

    let mut positional: Vec<String> = Vec::new();
    let mut write_mode = false;
    let mut force_use = false;
    let mut force_ask = false;
    let mut cli_large: Option<bool> = None;
    let mut cli_notify: Option<bool> = None;
    let mut cli_behavior: Option<bool> = None;

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "--reset-key" => {
                save_key(&dir, 1);
                return;
            }
            "--reset-key2" => {
                save_key(&dir, 2);
                return;
            }
            "--reset-key3" => {
                save_key(&dir, 3);
                return;
            }
            "--reset-key4" => {
                save_key(&dir, 4);
                return;
            }
            "--write-config" | "--config" => write_mode = true,
            "--use-config" => force_use = true,
            "--ask" => force_ask = true,
            "--allow-large-uploads" => cli_large = Some(true),
            "--no-large-uploads" => cli_large = Some(false),
            "--notify" => cli_notify = Some(true),
            "--no-notify" => cli_notify = Some(false),
            "--behavior" => cli_behavior = Some(true),
            "--no-behavior" => cli_behavior = Some(false),
            "--" => {
                positional.extend(args.by_ref());
            }
            s if s.starts_with('-') => {
                eprintln!("Unknown option: {s}");
                print_help();
                std::process::exit(1);
            }
            _ => positional.push(a),
        }
    }

    let log_path = {
        let base = log_dir.join(format!("scan_{}.log", chrono::Local::now().format("%Y%m%d-%H%M%S")));
        if base.exists() {
            log_dir.join(format!(
                "scan_{}_{}.log",
                chrono::Local::now().format("%Y%m%d-%H%M%S"),
                std::process::id()
            ))
        } else {
            base
        }
    };
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(&log_path) {
        if let Ok(mut g) = LOG.lock() {
            *g = Some(f);
        }
    }
    say!("Logging this run to: {}", file_uri(&log_path));

    let mut cfg = Cfg::default();
    load_cfg(&cfg_path, &mut cfg);

    if write_mode {
        say!("Answer the questions below to set your saved defaults.");
        run_prompts(&mut cfg);
        cfg.skip = yn("Skip these prompts entirely on future runs (always use this saved config)", cfg.skip);
        write_cfg(&cfg_path, &cfg);
        return;
    }

    let keys = load_keys(&dir);
    if keys.is_empty() {
        eprintln!("No usable API key.");
        std::process::exit(1);
    }

    if force_use || (cfg.skip && !force_ask) {
    } else {
        run_prompts(&mut cfg);
    }
    if let Some(v) = cli_large {
        cfg.large = v;
    }
    if let Some(v) = cli_notify {
        cfg.notify = v;
    }
    if let Some(v) = cli_behavior {
        cfg.behavior = v;
    }

    let client = Client::builder()
        .timeout(None::<Duration>)
        .build()
        .expect("failed to build HTTP client");

    let mut app = App {
        client,
        keys,
        idx: 0,
        cfg,
        tab_count: 0,
        missing: Vec::new(),
        report_urls: Vec::new(),
        uploaded: Vec::new(),
        malware: Vec::new(),
        behavior_unavailable: false,
    };

    let mut to_scan: Vec<PathBuf> = Vec::new();
    if positional.is_empty() {
        to_scan.push(PathBuf::from("."));
    } else {
        for a in &positional {
            let p = PathBuf::from(a);
            if p.exists() {
                to_scan.push(p);
            } else {
                say!("Error: '{a}' does not exist - skipping.");
            }
        }
    }
    if to_scan.is_empty() {
        say!("No files or folders to scan.");
        ask("Press Enter to close this window...");
        return;
    }

    say!("Collecting files...");
    let mut all: Vec<PathBuf> = Vec::new();
    for item in &to_scan {
        if item.is_dir() {
            for e in WalkDir::new(item).into_iter().filter_map(Result::ok) {
                if e.file_type().is_file() {
                    all.push(e.path().to_path_buf());
                }
            }
        } else if item.is_file() {
            all.push(item.clone());
        } else {
            say!("Warning: '{}' is not a regular file or directory.", item.display());
        }
    }
    let total = all.len();
    if total == 0 {
        say!("No regular files found to scan.");
        ask("Press Enter to close this window...");
        return;
    }

    say!("Found {total} files to scan.");
    if !yn("Do you want to proceed?", true) {
        say!("Aborted.");
        return;
    }

    say!("Starting VirusTotal scan...");
    say!("------------------------------------------------------------");
    for f in &all {
        app.process_file(f);
        say!("");
    }
    say!("------------------------------------------------------------");
    say!("All files processed.");

    if !app.cfg.upload_missing && !app.missing.is_empty() {
        say!("Found {} files with no VirusTotal report.", app.missing.len());
        let mut filtered: Vec<PathBuf> = Vec::new();
        for f in std::mem::take(&mut app.missing) {
            match fs::metadata(&f) {
                Ok(m) if m.len() <= MAX_UPLOAD => filtered.push(f),
                _ => say!(
                    "   ⚠️  Skipping oversized file: {} (>650MB)",
                    f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                ),
            }
        }
        app.missing = filtered;

        if !app.missing.is_empty() {
            if yn(&format!("Do you want to upload these {} files now?", app.missing.len()), false) {
                if yn("Are you sure?", false) {
                    app.cfg.batch = yn("Open uploaded files' report in the browser", app.cfg.batch);
                    say!("Uploading {} files...", app.missing.len());
                    let list = std::mem::take(&mut app.missing);
                    for f in list {
                        let fdir = f.parent().map(Path::to_path_buf).unwrap_or_default();
                        let fbase = f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        say!("➜ Processing: {}/", fdir.display());
                        say!("   📂 Open Folder: {}", dir_uri(&fdir));
                        say!("   📄 File: {fbase}");
                        let batch = app.cfg.batch;
                        app.upload_file(&f, None, batch);
                        say!("");
                    }
                } else {
                    say!("Upload cancelled.");
                }
            } else {
                say!("Upload skipped.");
            }
        } else {
            say!("No uploadable files (all oversized).");
        }
    }

    if !app.uploaded.is_empty() {
        say!("You uploaded {} file(s) this run.", app.uploaded.len());
        if yn("View results of the uploaded files now, oldest to newest?", true) {
            let mut urls: Vec<String> = Vec::new();
            for i in 0..app.uploaded.len() {
                if let Some(u) = app.print_uploaded_result(i) {
                    urls.push(u);
                }
            }
            if !urls.is_empty() {
                if yn(&format!("Open {} of these report(s) in the browser too?", urls.len()), false) {
                    for u in &urls {
                        let _ = open::that(u);
                        sleep(Duration::from_millis(500));
                    }
                    say!("Opened in browser.");
                } else {
                    say!("Skipped opening in browser.");
                }
            }
        } else {
            say!("Skipped viewing uploaded-file reports.");
        }
    }

    if !app.cfg.scan && !app.report_urls.is_empty() {
        say!("Found {} report links that were not opened.", app.report_urls.len());
        if yn("Open all report links in the browser now?", false) {
            say!("Opening {} report links in background...", app.report_urls.len());
            for u in &app.report_urls {
                let _ = open::that(u);
                sleep(Duration::from_millis(500));
            }
            say!("All links opened.");
        } else {
            say!("Skipped opening report links.");
        }
    }

    if !app.malware.is_empty() {
        say!("------------------------------------------------------------");
        say!("Malware detected.");
        for m in &app.malware {
            say!("File: {}", m.path.display());
            say!("   SHA256: {}", m.sha);
            print_stats(&m.stats);
            say!("   🔗 Report: {}", m.url);
            say!("   📂 Open Folder: {}", dir_uri(&m.dir));
            say!("   📄 File: {}", m.base);
            say!("");
        }
        say!("{} of {} file(s) flagged as malicious/suspicious.", app.malware.len(), total);
    }

    say!("Full log saved to: {}", file_uri(&log_path));
    ask("Press Enter to close this window...");
}