use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const MAGIC_V40: u32 = 0x07564428;
const MAGIC_V41: u32 = 0x07564429;

struct Out {
    buf: String,
}

impl Out {
    fn line(&mut self, s: &str) {
        println!("{s}");
        self.buf.push_str(s);
        self.buf.push('\n');
    }
}

enum Kv {
    Obj(HashMap<String, Kv>),
    Str(String),
    Other,
}

fn rd_u32(d: &[u8], p: usize) -> Result<u32, String> {
    d.get(p..p + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map(u32::from_le_bytes)
        .ok_or_else(|| "Truncated data".to_string())
}

fn read_cstring(d: &[u8], pos: usize) -> Result<(String, usize), String> {
    let rest = d.get(pos..).ok_or("Invalid string")?;
    let n = rest.iter().position(|&b| b == 0).ok_or("Invalid string")?;
    Ok((String::from_utf8_lossy(&rest[..n]).into_owned(), pos + n + 1))
}

fn read_string_table(d: &[u8], off: i64) -> Result<Vec<String>, String> {
    if off < 0 || off as usize + 4 > d.len() {
        return Err("Invalid string table offset".into());
    }
    let count = rd_u32(d, off as usize)?;
    let mut pos = off as usize + 4;
    let mut table = Vec::new();
    for _ in 0..count {
        let (s, np) = read_cstring(d, pos).map_err(|_| "Invalid string table".to_string())?;
        table.push(s);
        pos = np;
    }
    Ok(table)
}

fn parse_kv(
    d: &[u8],
    pos: &mut usize,
    end: usize,
    table: Option<&Vec<String>>,
) -> Result<HashMap<String, Kv>, String> {
    let mut result = HashMap::new();
    while *pos < end {
        let t = d[*pos];
        *pos += 1;
        if t == 0x08 {
            return Ok(result);
        }
        let key = match table {
            Some(tb) => {
                if *pos + 4 > end {
                    return Err("Truncated key index".into());
                }
                let i = rd_u32(d, *pos)? as usize;
                *pos += 4;
                tb.get(i).cloned().ok_or("Invalid string table index")?
            }
            None => {
                let (k, np) = read_cstring(d, *pos)?;
                *pos = np;
                k
            }
        };
        match t {
            0x00 => {
                let v = parse_kv(d, pos, end, table)?;
                result.insert(key, Kv::Obj(v));
            }
            0x01 => {
                let (v, np) = read_cstring(d, *pos)?;
                *pos = np;
                result.insert(key, Kv::Str(v));
            }
            0x02 | 0x03 | 0x04 | 0x06 => {
                if *pos + 4 > end {
                    return Err("Truncated value".into());
                }
                *pos += 4;
                result.insert(key, Kv::Other);
            }
            0x07 => {
                if *pos + 8 > end {
                    return Err("Truncated uint64".into());
                }
                *pos += 8;
                result.insert(key, Kv::Other);
            }
            0x05 => {
                let start = *pos;
                while *pos + 1 < end {
                    if d[*pos] == 0 && d[*pos + 1] == 0 {
                        break;
                    }
                    *pos += 2;
                }
                if *pos + 1 >= end {
                    return Err("Truncated wide string".into());
                }
                let units: Vec<u16> = d[start..*pos]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                *pos += 2;
                result.insert(key, Kv::Str(String::from_utf16_lossy(&units)));
            }
            _ => return Err(format!("Unknown VDF type: {t:#x}")),
        }
    }
    Ok(result)
}

fn pick(kv: &HashMap<String, Kv>) -> Option<(String, String)> {
    let Some(Kv::Obj(app)) = kv.get("appinfo") else { return None };
    let Some(Kv::Obj(common)) = app.get("common") else { return None };
    let Some(Kv::Str(name)) = common.get("name") else { return None };
    let name = name.replace(['\t', '\n', '\r'], " ").trim().to_string();
    if name.is_empty() {
        return None;
    }
    let ty = match common.get("type") {
        Some(Kv::Str(s)) => s.clone(),
        _ => "unknown".to_string(),
    };
    Some((name, ty))
}

fn extract_names(
    path: &Path,
    wanted: &HashSet<u64>,
) -> Result<BTreeMap<u64, (String, String)>, String> {
    let data = fs::read(path).map_err(|e| e.to_string())?;
    if data.len() < 8 {
        return Err("appinfo.vdf is too small".into());
    }
    let magic = rd_u32(&data, 0)?;
    let (table, mut pos): (Option<Vec<String>>, usize) = if magic == MAGIC_V41 {
        if data.len() < 16 {
            return Err("Invalid v41 header".into());
        }
        let off = i64::from_le_bytes(<[u8; 8]>::try_from(&data[8..16]).unwrap());
        (Some(read_string_table(&data, off)?), 16)
    } else if magic == MAGIC_V40 {
        (None, 8)
    } else {
        return Err(format!("Unsupported appinfo.vdf format: {magic:#x}"));
    };

    let len = data.len();
    let mut names = BTreeMap::new();
    while pos + 8 <= len {
        let appid = rd_u32(&data, pos)?;
        if appid == 0 {
            break;
        }
        let size = rd_u32(&data, pos + 4)? as usize;
        if size < 60 {
            break;
        }
        let record_end = pos + 8 + size;
        if record_end > len {
            break;
        }
        if wanted.contains(&(appid as u64)) {
            let mut kp = pos + 8 + 60;
            if let Ok(kv) = parse_kv(&data, &mut kp, record_end, table.as_ref()) {
                if let Some(entry) = pick(&kv) {
                    names.insert(appid as u64, entry);
                }
            }
        }
        pos = record_end;
    }
    Ok(names)
}

fn find_steam_root() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") {
            if let Ok(p) = k.get_value::<String, _>("SteamPath") {
                c.push(PathBuf::from(p));
            }
        }
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(b) = std::env::var(var) {
            c.push(PathBuf::from(b).join("Steam"));
        }
    }
    c.into_iter().find(|p| p.is_dir())
}

fn steam(out: &mut Out) {
    out.line("## Steam Games");
    out.line("");
    let Some(root) = find_steam_root() else {
        out.line("[!] Steam installation not found.");
        return;
    };
    let cache = root.join("appcache").join("librarycache");
    let appinfo = root.join("appcache").join("appinfo.vdf");
    out.line(&format!("- Steam root: `{}`", root.display()));

    if !cache.is_dir() {
        out.line(&format!("- [!] Steam library cache not found: `{}`", cache.display()));
        return;
    }
    if !appinfo.is_file() {
        out.line(&format!("- [!] Steam appinfo.vdf not found: `{}`", appinfo.display()));
        return;
    }

    let mut ids: Vec<u64> = fs::read_dir(&cache)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.path().is_dir())
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                        n.parse().ok()
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    ids.sort_unstable();

    if ids.is_empty() {
        out.line("- [!] No numeric Steam AppIDs found.");
        return;
    }

    out.line(&format!("- Found {} Steam AppIDs.", ids.len()));
    out.line("- Reading local appinfo.vdf...");
    out.line("");

    let wanted: HashSet<u64> = ids.iter().copied().collect();
    let names = match extract_names(&appinfo, &wanted) {
        Ok(n) => n,
        Err(e) => {
            out.line(&format!("[!] Parser error: {e}"));
            out.line("[!] Failed to parse appinfo.vdf.");
            return;
        }
    };

    let mut found = 0;
    let mut unknown = 0;
    for id in &ids {
        match names.get(id) {
            Some((name, ty)) => {
                out.line(&format!("- [{id}] [{ty}] {name}"));
                found += 1;
            }
            None => {
                out.line(&format!("- [{id}] Unknown"));
                unknown += 1;
            }
        }
    }

    out.line("");
    out.line("### Steam summary");
    out.line("");
    out.line(&format!("- AppIDs found: {}", ids.len()));
    out.line(&format!("- Names found: {found}"));
    out.line(&format!("- Unknown: {unknown}"));
}

fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
}

fn items_of(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        _ => Vec::new(),
    }
}

fn epic_titles(v: &Value) -> Vec<String> {
    let root = ["library", "gamesOverride"]
        .into_iter()
        .filter_map(|k| v.get(k))
        .find(|x| truthy(x))
        .unwrap_or(v);
    items_of(root)
        .into_iter()
        .filter_map(|i| {
            i.get("title")
                .filter(|t| truthy(t))
                .or_else(|| i.get("about").and_then(|a| a.get("title")).filter(|t| truthy(t)))
                .and_then(|t| t.as_str())
                .map(String::from)
        })
        .collect()
}

fn epic(out: &mut Out, cache: &Option<PathBuf>) {
    out.line("");
    out.line("## Epic Games (Heroic)");
    out.line("");
    let mut found = false;
    match cache {
        Some(dir) if dir.is_dir() => {
            let mut files: Vec<String> = fs::read_dir(dir)
                .map(|rd| {
                    rd.filter_map(Result::ok)
                        .filter(|e| e.path().is_file())
                        .map(|e| e.file_name().to_string_lossy().to_string())
                        .filter(|n| n.ends_with(".json"))
                        .collect()
                })
                .unwrap_or_default();
            files.sort();
            for pat in ["legendary", "epic"] {
                for name in files.iter().filter(|n| n.contains(pat)) {
                    let Ok(text) = fs::read_to_string(dir.join(name)) else { continue };
                    let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                    let titles = epic_titles(&v);
                    if titles.is_empty() {
                        continue;
                    }
                    found = true;
                    out.line(&format!("### Found in: {name}"));
                    out.line("");
                    for t in titles {
                        out.line(&format!("- {t}"));
                    }
                    out.line("");
                }
            }
        }
        _ => {
            out.line("[!] Heroic cache not found:");
            out.line(&format!(
                "`{}`",
                cache.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
            ));
            out.line("");
        }
    }
    if !found {
        out.line("[!] No Epic Games library files found.");
    }
}

fn gog(out: &mut Out, cache: &Option<PathBuf>) {
    out.line("");
    out.line("## GOG Games (Heroic)");
    out.line("");
    let file = cache.as_ref().map(|d| d.join("gog_library.json")).unwrap_or_default();
    if !file.is_file() {
        out.line("[!] GOG library file not found:");
        out.line(&format!("`{}`", file.display()));
        return;
    }
    let parsed = fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let Some(v) = parsed else {
        out.line("[!] Error parsing GOG JSON file.");
        return;
    };
    let root = match &v {
        Value::Object(_) => v.get("games").filter(|g| truthy(g)).unwrap_or(&v),
        _ => &v,
    };
    for i in items_of(root) {
        let Some(title) = i.get("title").and_then(|t| t.as_str()) else { continue };
        let installed = i.get("is_installed").map(truthy).unwrap_or(false);
        out.line(&format!(
            "- {title} [{}]",
            if installed { "Installed" } else { "Not Installed" }
        ));
    }
}

fn main() {
    let heroic = dirs::config_dir().map(|d| d.join("heroic").join("store_cache"));
    let mut out = Out { buf: String::new() };

    steam(&mut out);
    epic(&mut out, &heroic);
    gog(&mut out, &heroic);

    out.line("");
    out.line("Done!");

    match dirs::document_dir() {
        Some(d) => {
            let path = d.join("game-list.md");
            match fs::write(&path, &out.buf) {
                Ok(_) => println!("\nSaved to {}", path.display()),
                Err(e) => eprintln!("\nCould not write {}: {e}", path.display()),
            }
        }
        None => eprintln!("\nCould not determine the Documents folder."),
    }
}