use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    slint_build::compile("ui/main.slint").expect("Не удалось собрать интерфейс Slint");
    println!("cargo:rerun-if-changed=assets/arronax-colour.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Иконка и версия EXE: нужны Проводнику, панели задач, установщику и «Свойствам файла».
    let version = env!("CARGO_PKG_VERSION");
    let parts: Vec<&str> = version.split('.').collect();
    let num = |i: usize| {
        parts
            .get(i)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0)
    };
    let version4 = format!("{},{},{},0", num(0), num(1), num(2));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::copy("assets/arronax-colour.ico", out.join("arronax-colour.ico"))
        .expect("Не удалось скопировать иконку");
    let rc = format!(
        "1 ICON \"arronax-colour.ico\"\r\n\
         1 VERSIONINFO\r\n\
         FILEVERSION {version4}\r\n\
         PRODUCTVERSION {version4}\r\n\
         FILEFLAGSMASK 0x3fL\r\n\
         FILEFLAGS 0x0L\r\n\
         FILEOS 0x40004L\r\n\
         FILETYPE 0x1L\r\n\
         FILESUBTYPE 0x0L\r\n\
         BEGIN\r\n\
           BLOCK \"StringFileInfo\"\r\n\
           BEGIN\r\n\
             BLOCK \"040904b0\"\r\n\
             BEGIN\r\n\
               VALUE \"CompanyName\", \"Rusty Inc\"\r\n\
               VALUE \"FileDescription\", \"Arronax Colour\"\r\n\
               VALUE \"FileVersion\", \"{version}\"\r\n\
               VALUE \"InternalName\", \"arronax-colour\"\r\n\
               VALUE \"OriginalFilename\", \"arronax-colour.exe\"\r\n\
               VALUE \"LegalCopyright\", \"Copyright (c) Rusty Inc\"\r\n\
               VALUE \"ProductName\", \"Arronax Colour\"\r\n\
               VALUE \"ProductVersion\", \"{version}\"\r\n\
             END\r\n\
           END\r\n\
           BLOCK \"VarFileInfo\"\r\n\
           BEGIN\r\n\
             VALUE \"Translation\", 0x409, 1200\r\n\
           END\r\n\
         END\r\n"
    );
    fs::write(out.join("arronax-colour.rc"), rc).unwrap();
    let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
        .join("Windows Kits/10/bin");
    let rc_exe = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(|| {
            fs::read_dir(sdk)
                .ok()?
                .flatten()
                .map(|d| d.path().join("x64/rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(rc_exe)
        .current_dir(&out)
        .args(["/nologo", "/fo", "arronax-colour.res", "arronax-colour.rc"])
        .status()
        .expect("Не найден rc.exe из Windows SDK");
    assert!(status.success(), "Не удалось собрать ресурсы Windows");
    println!(
        "cargo:rustc-link-arg-bins={}",
        out.join("arronax-colour.res").display()
    );
}
