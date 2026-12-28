use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_in_windows_sdk(exe_name: &str) -> Option<PathBuf> {
    let kits_root = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut dirs: Vec<PathBuf> = fs::read_dir(&kits_root)
        .ok()?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort_by_key(|p| {
        p.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .split('.')
            .filter_map(|part| part.parse::<u32>().ok())
            .collect::<Vec<u32>>()
    });
    for d in dirs.into_iter().rev() {
        let candidate = d.join("x64").join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_tool(env_var: &str, exe_name: &str) -> Option<PathBuf> {
    if let Some(custom) = env::var_os(env_var) {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let p = dir.join(exe_name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    find_in_windows_sdk(exe_name)
}

fn run_checked(cmd: &mut Command, label: &str) {
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("failed to run {label}: {e}"));
    if !status.success() {
        panic!("{label} failed with status {status}");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=assets/AppIcon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let ico = Path::new(&env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("assets/AppIcon.ico");
    let ico_rc = ico.display().to_string().replace('\\', "/");

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let mut parts: Vec<u32> = version
        .split('.')
        .map(|p| p.parse::<u32>().unwrap_or(0))
        .collect();
    while parts.len() < 4 {
        parts.push(0);
    }
    let vstr = format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], parts[3]);

    let rc_content = format!(
        r#"1 ICON "{ico_rc}"

1 VERSIONINFO
FILEVERSION {0},{1},{2},{3}
PRODUCTVERSION {0},{1},{2},{3}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "B1anker"
            VALUE "FileDescription", "Surge Pilot"
            VALUE "FileVersion", "{vstr}"
            VALUE "InternalName", "surge-pilot"
            VALUE "OriginalFilename", "surge-pilot.exe"
            VALUE "ProductName", "Surge Pilot"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#,
        parts[0], parts[1], parts[2], parts[3]
    );

    let rc_path = out_dir.join("app.rc");
    fs::write(&rc_path, rc_content).expect("write app.rc");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        let rc_tool = find_tool("RC", "rc.exe").expect("rc.exe not found for MSVC icon embedding");
        let res_path = out_dir.join("app.res");
        run_checked(
            Command::new(rc_tool)
                .arg("/nologo")
                .arg("/fo")
                .arg(&res_path)
                .arg(&rc_path),
            "rc.exe",
        );
        println!("cargo:rustc-link-arg={}", res_path.display());
    } else {
        let windres =
            find_tool("WINDRES", "windres.exe").expect("windres.exe not found for GNU icon embedding");
        let obj_path = out_dir.join("app_res.o");
        run_checked(
            Command::new(windres)
                .arg("--input-format=rc")
                .arg("--output-format=coff")
                .arg("-i")
                .arg(&rc_path)
                .arg("-o")
                .arg(&obj_path),
            "windres",
        );
        println!("cargo:rustc-link-arg={}", obj_path.display());
    }
}
