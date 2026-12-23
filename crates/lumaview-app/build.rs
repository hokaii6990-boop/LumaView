use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(output) = Command::new("where").arg("rc.exe").output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(first) = stdout.lines().next().map(str::trim)
            && !first.is_empty()
        {
            return Some(PathBuf::from(first));
        }
    }

    let kits_root = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(kits_root)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}

fn find_kits_include_dirs(rc_exe: &Path) -> Vec<PathBuf> {
    let Some(ver_dir) = rc_exe.parent().and_then(Path::parent) else {
        return Vec::new();
    };
    let Some(version) = ver_dir.file_name() else {
        return Vec::new();
    };
    let Some(kits_10) = ver_dir.parent().and_then(Path::parent) else {
        return Vec::new();
    };
    let inc_root = kits_10.join("Include").join(version);
    ["um", "shared", "ucrt"]
        .into_iter()
        .map(|sub| inc_root.join(sub))
        .filter(|p| p.is_dir())
        .collect()
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let assets_dir = manifest_dir.join("..").join("..").join("assets");
    let rc_file = assets_dir.join("lumaview.rc");
    let ico_file = assets_dir.join("lumaview.ico");

    println!("cargo:rerun-if-changed={}", rc_file.display());
    println!("cargo:rerun-if-changed={}", ico_file.display());
    let icons_dir = assets_dir.join("icons");
    if let Ok(entries) = std::fs::read_dir(&icons_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("ico") {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; LumaView.exe will not embed icon/version");
        return;
    };

    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let mut parts = pkg_ver.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(1);
    let patch = parts.next().unwrap_or(0);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res_file = out_dir.join("lumaview.res");

    let mut cmd = Command::new(&rc_exe);
    cmd.current_dir(&assets_dir)
        .arg("/nologo")
        .arg("/c65001")
        .arg(format!("/DLUMAVIEW_VER_MAJOR={major}"))
        .arg(format!("/DLUMAVIEW_VER_MINOR={minor}"))
        .arg(format!("/DLUMAVIEW_VER_PATCH={patch}"))
        .arg(format!("/DLUMAVIEW_VER_STR=\"{pkg_ver}\""));

    for inc in find_kits_include_dirs(&rc_exe) {
        cmd.arg("/I").arg(inc);
    }

    let status = cmd
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .expect("failed to execute rc.exe");

    assert!(status.success(), "rc.exe failed to compile lumaview.rc");
    println!("cargo:rustc-link-arg-bin=LumaView={}", res_file.display());
}
