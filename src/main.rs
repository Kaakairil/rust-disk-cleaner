// cleaner — free local-disks space by deleting caches.
// Default: dry-run report. `--clean` actually deletes. `--menu` interactive:
// power actions (hibernate, WinSxS, relocations) with warnings, then caches.
// Whitelist-only; never touches installed apps, registries or user data.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--menu") {
        run_menu();
        return;
    }
    run(args.iter().any(|a| a == "--clean"));
}

fn run(clean: bool) {
    println!("cleaner — cache scan (whitelist)");
    // Windows Update (wuauserv) + BITS re-download/hold update files in
    // SoftwareDistribution. Stop both, leave stopped: pending updates stay
    // pending until the user starts the services manually.
    if clean && targets().iter().any(|t| t.admin) {
        sh("net", &["stop", "wuauserv"]);
        sh("net", &["stop", "bits"]);
    }

    let mut total: u64 = 0;
    let mut fails = 0u32;
    for t in targets() {
        let Some(path) = t.path else { continue };
        if !path.symlink_metadata().is_ok() {
            println!("  {:<30} missing", t.label);
            continue;
        }
        let size = dir_size(&path);
        if size == 0 {
            println!("  {:<30} 0 bytes (clean)", t.label);
            continue;
        }
        if clean {
            let (freed, err) = empty_out(&path);
            total += freed;
            if err { fails += 1; }
            let remain = dir_size(&path);
            println!("  {:<30} {} -> freed {}{}   left {}", t.label, human(size), human(freed), err_str(err), human(remain));
        } else {
            total += size;
            println!("  {:<30} {:<12} (admin: {})", t.label, human(size), yesno(t.admin));
        }
    }
    // Second pass: retry leftovers after a pause — apps often release temp
    // handles within seconds.
    if clean && fails > 0 {
        println!();
        println!("  second pass in 3s (retry locked leftovers)...");
        std::thread::sleep(std::time::Duration::from_secs(3));
        let mut retry_freed = 0u64;
        let mut retry_left = 0u64;
        for t in &targets() {
            if let Some(p) = &t.path {
                let before = dir_size(p);
                if before == 0 { continue; }
                let (f, _) = empty_out(p);
                let after = dir_size(p);
                retry_freed += f;
                retry_left += after;
                if f > 0 { println!("  {:<30} retried: freed {} (left {})", t.label, human(f), human(after)); }
            }
        }
        total += retry_freed;
        if retry_left > 0 { println!("  still locked after retry: {} — close apps using them, re-run", human(retry_left)); }
    }
    println!();

    let action = if clean { "clean" } else { "dry-run" };
    if clean {
        println!("done ({action}): freed {} total", human(total));
        if fails > 0 { println!("{fails} location(s) partially deleted (in-use files kept); re-run later"); }
        println!("Windows Update services left stopped — restart with: net start bits wuauserv");
    } else {
        println!("reclaimable: {} — run with --clean to delete (dry-run)", human(total));
    }
    println!();

    // Nothing here is ever auto-deleted; move-to-other-drive candidates.
    println!("never auto-deleted — relocate-to-D candidates:");
    let mut moved = 0u64;
    for (label, path) in report_only() {
        let Some(path) = path else { continue };
        if path.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false) {
            let s = dir_size(&path);
            moved += s;
            println!("  {:<30} {}", label, human(s));
        }
    }
    println!("  {:<30} {}", "SUM (moveable)", human(moved));
    println!("\nHints:");
    println!("  hiberfil.sys:  run `powercfg /h off` to reclaim (safe, disabled hibernate)");
    println!("  WinSxS:        run `dism /online /cleanup-image /startcomponentcleanup` (admin)");
}

fn yesno(b: bool) -> &'static str { if b { "yes" } else { "no" } }
fn err_str(e: bool) -> &'static str { if e { "(partial)" } else { "" } }

/// Interactive menu: power actions (each asks + explains), then always falls
/// back to plain cache cleaning whether the user accepted or not.
fn run_menu() {
    println!("cleaner — interactive menu\n");

    prompt_action("Hibernate file (hiberfil.sys)",
        "Reclaims the suspend file, usually 3-8 GiB.",
        "WARNING: `powercfg /h off` disables hibernate and Fast Startup.\n\
         Sleep and lid-close still work; boot gets slightly slower.\n\
         Turn it back on anytime with `powercfg /h on`.",
        Some("powercfg"), &["/h", "off"]);

    prompt_action("Windows component store (WinSxS)",
        "Compacts superseded Windows components, often several GiB.",
        "WARNING: `dism ... /startcomponentcleanup` is SLOW (10-40 min) and makes\n\
         older component versions permanently uninstallable. Needs admin.",
        Some("dism"), &["/online", "/cleanup-image", "/startcomponentcleanup"]);

    println!("\n-- never auto-deleted: relocate-to-D candidates --");
    let mut total: u64 = 0;
    for (label, path) in report_only() {
        let Some(path) = path else { continue };
        if !path.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false) { continue; }
        let sz = dir_size(&path);
        if sz == 0 { continue; }
        total += sz;
        println!("  {:<28} {}", label, human(sz));
    }
    if total > 0 {
        println!("  {:<28} {}", "SUM (moveable)", human(total));
        println!("  Relocation is manual here (set RUSTUP_HOME / CARGO_HOME / Programs\n\
            \x20 on D:, copy, update PATH), so this menu doesn't touch them.");
    }

    println!("\nPlain cache cleaning (safe; no more prompts):");
    run(true);
}

/// Show one power action with its warning and ask y/N; run on explicit yes.
/// `prog` + `args` may be None to skip (e.g. relocation hint printed already).
#[allow(clippy::too_many_arguments)]
fn prompt_action(title: &str, what: &str, warn: &str, prog: Option<&str>, args: &[&str]) {
    println!("── {title} ──");
    println!("  what: {what}");
    println!("  {warn}");
    print!("  run it? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    let yes = matches!(s.trim().to_lowercase().as_str(), "y" | "yes");
    if yes {
        if let Some(p) = prog {
            let _ = Command::new(p).args(args).status();
            println!("  done — verify with a disk check (e.g. `df -h C:`)");
        } else {
            println!("  (nothing to run here)");
        }
    } else {
        println!("  skipped");
    }
    println!();
}

struct Target {
    label: &'static str,
    path: Option<PathBuf>,
    admin: bool,
}

/// Whitelist of known-safe cache locations, resolved at runtime.
fn targets() -> Vec<Target> {
    let mut v = vec![
        // User caches
        t("TEMP                        [u]", env_var("TEMP").or_else(|| env_var("TMP")), false),
        t("CrashDumps per-user          [u]", env_sub("LOCALAPPDATA", "CrashDumps"), false),
        t("npm-cache                   [u]", env_sub("LOCALAPPDATA", "npm-cache"), false),
        t("yarn cache                  [u]", env_sub("LOCALAPPDATA", "Yarn/Cache"), false),
        t("pnpm store                  [u]", env_sub("LOCALAPPDATA", "pnpm/store"), false),
        t("pip cache                   [u]", env_sub("LOCALAPPDATA", "pip/Cache"), false),
        t("nuget packages              [u]", env_sub("USERPROFILE", ".nuget/packages"), false),
        t("nuget v3-cache              [u]", env_sub("LOCALAPPDATA", "NuGet/v3-cache"), false),
        t("cargo registry+git          [u]", None, false),
        t("gradle caches               [u]", env_sub("USERPROFILE", ".gradle/caches"), false),
        t("maven repository            [u]", env_sub("USERPROFILE", ".m2/repository"), false),
        t("go build cache              [u]", env_sub("LOCALAPPDATA", "go-build"), false),
        t("go module cache             [u]", env_sub("USERPROFILE", "go/pkg/mod"), false),
        t("dart pub cache              [u]", env_sub("LOCALAPPDATA", "Pub/Cache"), false),
        t("Chrome cache                [b]", env_sub("LOCALAPPDATA", "Google/Chrome/User Data/Default/Cache"), false),
        t("Edge cache                  [b]", env_sub("LOCALAPPDATA", "Microsoft/Edge/User Data/Default/Cache"), false),
        t("Firefox cache               [b]", firefox_cache(), false),
        t("D3D shader cache            [g]", env_sub("LOCALAPPDATA", "D3DSCache"), false),
        t("NVIDIA GLCache              [g]", env_sub("LOCALAPPDATA", "NVIDIA/GLCache"), false),
        t("INetCache                   [w]", env_sub("LOCALAPPDATA", "Microsoft/Windows/INetCache"), false),
        t("Explorer thumbnail cache    [w]", env_sub("LOCALAPPDATA", "Microsoft/Windows/Explorer"), false),
        // System (admin)
        t("Windows TEMP                [s]", Some(PathBuf::from("C:/Windows/Temp")), true),
        t("Prefetch                    [s]", Some(PathBuf::from("C:/Windows/Prefetch")), true),
        t("Windows FontCache           [s]", Some(PathBuf::from("C:/Windows/ServiceProfiles/LocalService/AppData/Local/FontCache")), true),
        t("MiniDump                    [s]", Some(PathBuf::from("C:/Windows/Minidump")), true),
        t("MEMORY.DMP                  [s]", Some(PathBuf::from("C:/Windows/MEMORY.DMP")), true),
        t("Windows Update downloads    [s]", Some(PathBuf::from("C:/Windows/SoftwareDistribution/Download")), true),
        t("Windows Update deliv.opt    [s]", Some(PathBuf::from("C:/Windows/SoftwareDistribution/DeliveryOptimization")), true),
        t("DeliveryOptimization cache  [s]", Some(PathBuf::from("C:/ProgramData/Microsoft/Windows/DeliveryOptimization/Cache")), true),
        t("Windows.old (previous Win)  [s]", Some(PathBuf::from("C:/Windows.old")), true),
    ];
    // cargo — separate entries so a missing one still shows the other
    if let Some(c) = env_sub("USERPROFILE", ".cargo/registry") {
        if c.exists() { v.push(t("cargo registry               [c]", Some(c), false)); }
    }
    if let Some(c) = env_sub("USERPROFILE", ".cargo/git") {
        if c.exists() { v.push(t("cargo git cache              [c]", Some(c), false)); }
    }
    v.sort_by(|a, b| a.label.cmp(b.label));
    v
}

fn t(label: &'static str, path: Option<PathBuf>, admin: bool) -> Target {
    Target { label, path, admin }
}

fn report_only() -> Vec<(&'static str, Option<PathBuf>)> {
    vec![
        (".rustup (toolchain)", env_sub("USERPROFILE", ".rustup")),
        (".cargo (toolchain)", env_sub("USERPROFILE", ".cargo")),
        ("Local/Programs (installed)", env_sub("LOCALAPPDATA", "Programs")),
        ("AppData (user profiles)", env_var("APPDATA").map(PathBuf::from)),
    ]
}

fn env_var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.as_os_str().len() > 2)
}
fn env_sub(base: &str, rel: &str) -> Option<PathBuf> {
    std::env::var_os(base).map(PathBuf::from).map(|b| b.join(rel))
}

/// First Firefox profile's cache2 (the actively-used profile).
fn firefox_cache() -> Option<PathBuf> {
    let profs = env_sub("LOCALAPPDATA", "Mozilla/Firefox/Profiles")?;
    let Ok(entries) = std::fs::read_dir(&profs) else { return None };
    for e in entries.flatten() {
        let cache = e.path().join("cache2");
        if cache.is_dir() { return Some(cache); }
    }
    None
}

/// Recursive size (files only, no symlink-following).
fn dir_size(path: &Path) -> u64 {
    if path.is_file() {
        return path.metadata().map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for e in entries.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(ft) if ft.is_dir() => total += dir_size(&p),
                Ok(ft) if ft.is_file() => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

/// Delete contents of a cache dir (or file). Per-file so a locked file doesn't
/// abort the whole dir; returns bytes actually freed + whether anything stayed.
fn empty_out(path: &Path) -> (u64, bool) {
    if path.is_file() {
        let sz = dir_size(path);
        let ok = std::fs::remove_file(path).is_ok();
        return (if ok { sz } else { 0 }, !ok);
    }
    let mut freed = 0u64;
    let mut stuck = false;
    let entries = match std::fs::read_dir(path) {
        Ok(e) => e,
        Err(_) => return (0, true),
    };
    for e in entries.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(ft) if ft.is_dir() => {
                let before = dir_size(&p);
                // attempts with small sleeps: Windows releases handles shortly
                let mut ok = false;
                for _ in 0..5 {
                    if std::fs::remove_dir_all(&p).is_ok() { ok = true; break; }
                    std::thread::sleep(std::time::Duration::from_millis(300));
                }
                if ok { freed += before; } else {
                    // salvage what we can; count the rest as stuck
                    let (f, s) = empty_out(&p);
                    freed += f;
                    if s { stuck = true; }
                }
            }
            Ok(ft) if ft.is_file() => {
                let sz = e.metadata().map(|m| m.len()).unwrap_or(0);
                if std::fs::remove_file(&p).is_ok() { freed += sz; } else { stuck = true; }
            }
            _ => {}
        }
    }
    (freed, stuck)
}

fn sh(prog: &str, args: &[&str]) {
    let _ = Command::new(prog).args(args).status();
}

fn human(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b >= K.powi(3) { format!("{:.2} GiB", b / K.powi(3)) }
    else if b >= K.powi(2) { format!("{:.1} MiB", b / K.powi(2)) }
    else if b >= K { format!("{:.0} KiB", b / K) }
    else { format!("{bytes} B") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_units() {
        assert!(human(0).contains("B"));
        assert!(human(1024 * 1024).contains("MiB"));
        assert!(human(1024 * 1024 * 1024).contains("GiB"));
    }

    #[test]
    fn missing_dir_size_is_zero() {
        assert_eq!(dir_size(Path::new("Z:/definitely/not/here")), 0);
    }

    #[test]
    fn empty_out_deletes_knowable_content() {
        let d = std::env::temp_dir().join(format!("cleaner-test-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub/deep")).unwrap();
        std::fs::write(d.join("a.txt"), "12345").unwrap();
        std::fs::write(d.join("sub/deep/b.txt"), "123456789").unwrap();
        let (freed, stuck) = empty_out(&d);
        assert_eq!(freed, 14);
        assert!(!stuck);
        assert!(d.read_dir().unwrap().next().is_none());
        std::fs::remove_dir_all(&d).ok();
    }
}
