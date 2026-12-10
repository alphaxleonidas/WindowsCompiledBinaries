use std::fs::OpenOptions;
use std::io::Write;
use std::process::{exit, Command, Stdio};

fn main() {
    let Some(dir) = dirs::document_dir() else {
        eprintln!("Could not determine the Documents folder.");
        exit(1);
    };
    let path = dir.join("game-list.md");
    let args: Vec<String> = std::env::args().skip(1).collect();

    let out = match Command::new("game-stats")
        .args(&args)
        .stderr(Stdio::inherit())
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Could not run game-stats: {e}");
            exit(1);
        }
    };

    if !out.status.success() {
        eprintln!("game-stats failed, nothing was appended.");
        exit(out.status.code().unwrap_or(1));
    }

    let mut f = match OpenOptions::new().create(true).append(true).open(&path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Could not open {}: {e}", path.display());
            exit(1);
        }
    };

    if let Err(e) = f.write_all(b"\n").and_then(|_| f.write_all(&out.stdout)) {
        eprintln!("Could not write {}: {e}", path.display());
        exit(1);
    }

    println!("Appended to {}", path.display());
}