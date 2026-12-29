//! Проверка и установка обновлений из публичных GitHub Releases.
//! Токены не используются: репозиторий и релизы открыты.

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const REPO: &str = "Ubronies/arronax-colour";
const EXE_ASSET: &str = "arronax-colour.exe";
const SETUP_PREFIX: &str = "ArronaxColour-Setup-";
const SETUP_STABLE: &str = "ArronaxColour-Setup.exe";
const MAX_SIZE: u64 = 128 * 1024 * 1024;
const OWNED_MARKER: &str = ".arronax-owned";
const RELEASE_DOWNLOAD_PREFIX: &str =
    "https://github.com/Ubronies/arronax-colour/releases/download/";

#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseInfo {
    pub version: String,
    pub html_url: String,
    pub download_url: Option<String>,
    pub installer_url: Option<String>,
    pub installer_sha256: Option<String>,
    pub installer_size: Option<u64>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    size: Option<u64>,
}

fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent("Arronax-Colour")
        .build()
        .into()
}

/// Сравнивает версии без учёта ведущей `v`; нестабильные не предлагаем.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |s: &str| semver::Version::parse(s.trim().trim_start_matches('v'));
    match (parse(latest), parse(current)) {
        (Ok(l), Ok(c)) => l.pre.is_empty() && l.build.is_empty() && l > c,
        _ => false,
    }
}

fn is_installer_asset(name: &str) -> bool {
    name == SETUP_STABLE
        || (name.starts_with(SETUP_PREFIX)
            && name.ends_with(".exe")
            && name.len() > SETUP_PREFIX.len() + 4)
}

pub fn parse_latest(body: &str) -> Result<ReleaseInfo> {
    let r: Release = serde_json::from_str(body).context("Не удалось разобрать ответ GitHub")?;
    ensure!(
        !r.draft && !r.prerelease,
        "Последний релиз не является стабильным"
    );
    let version = r.tag_name.trim_start_matches('v').to_string();
    ensure!(
        semver::Version::parse(&version).is_ok(),
        "Неверный номер версии релиза"
    );
    let download_url = r
        .assets
        .iter()
        .find(|a| a.name == EXE_ASSET)
        .map(|a| a.browser_download_url.clone());
    let installer = r.assets.iter().find(|a| is_installer_asset(&a.name));
    let installer_url = installer.map(|a| a.browser_download_url.clone());
    let installer_sha256 = installer
        .and_then(|a| a.digest.as_deref())
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()));
    let installer_size = installer.and_then(|a| a.size);
    Ok(ReleaseInfo {
        version,
        html_url: r.html_url,
        download_url,
        installer_url,
        installer_sha256,
        installer_size,
    })
}

/// Возвращает `Some`, только если на GitHub есть более новая стабильная версия.
pub fn check() -> Result<Option<ReleaseInfo>> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut r = agent(20)
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| anyhow::anyhow!("Нет связи с GitHub. Проверьте подключение."))?;
    let status = r.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if status != 200 {
        bail!("GitHub вернул ошибку {status}");
    }
    let body = r
        .body_mut()
        .read_to_string()
        .context("Не удалось прочитать ответ GitHub")?;
    let info = parse_latest(&body)?;
    Ok(is_newer(&info.version, env!("CARGO_PKG_VERSION")).then_some(info))
}

/// Папка штатной установки для текущего пользователя.
/// `ARRONAX_INSTALL_DIR` позволяет направить миграцию/установку в тестовый каталог.
pub fn install_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ARRONAX_INSTALL_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Programs")
        .join("ArronaxColour")
}

pub fn installed_exe() -> PathBuf {
    install_dir().join(EXE_ASSET)
}

/// Сравнивает пути без учёта регистра (Windows), даже если файла ещё нет.
pub fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

/// Портативная SHA-256 (FIPS 180-4) без внешних зависимостей — для проверки digest релиза.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, b) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

/// Метка принадлежности папки установки приложению (с версией).
pub fn owned_marker_path(dir: &Path) -> PathBuf {
    dir.join(OWNED_MARKER)
}

pub fn write_owned_marker(dir: &Path, version: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(owned_marker_path(dir), format!("ArronaxColour {version}\n"))?;
    Ok(())
}

pub fn read_owned_marker_version(dir: &Path) -> Option<semver::Version> {
    let text = std::fs::read_to_string(owned_marker_path(dir)).ok()?;
    let ver = text.split_whitespace().nth(1)?;
    semver::Version::parse(ver.trim_start_matches('v')).ok()
}

fn default_install_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .map(|p| p.join("Programs").join("ArronaxColour"))
}

/// Разрешена ли автоматическая миграция из текущего файла в папку установки.
/// Нельзя заменять уже установленную версию, если она не помечена как более старая,
/// или если в папке уже есть управляемая установка без нашей метки.
pub fn migration_allowed(current_version: &str, current_exe: &Path, target_dir: &Path) -> bool {
    let target = target_dir.join(EXE_ASSET);
    if same_path(current_exe, &target) {
        return false;
    }
    if !target.exists() {
        return true;
    }
    let Some(current) = semver::Version::parse(current_version.trim_start_matches('v')).ok() else {
        return false;
    };
    match read_owned_marker_version(target_dir) {
        Some(installed) => current > installed,
        None => false,
    }
}

/// Безопасная очистка папки установки: только известные файлы приложения,
/// без рекурсивного удаления чужих данных. Каталог удаляется, только если опустел.
/// Возвращает число оставшихся в каталоге посторонних элементов.
pub fn safe_cleanup_install_dir(dir: &Path) -> Result<usize> {
    ensure!(dir.is_absolute(), "Небезопасный путь установки");
    let has_marker = owned_marker_path(dir).is_file();
    let is_default = default_install_dir()
        .map(|d| same_path(&d, dir))
        .unwrap_or(false);
    if !has_marker && !is_default {
        bail!(
            "Каталог не подтверждён как установка Arronax Colour (нет метки .arronax-owned) — удаление отменено"
        );
    }
    if !dir.exists() {
        return Ok(0);
    }
    // Удаляем только известные файлы самого приложения. unins000.* принадлежат Inno Setup
    // и удаляются штатным деинсталлятором, здесь их не трогаем.
    for name in [EXE_ASSET, "arronax-colour.exe.new", OWNED_MARKER] {
        let path = dir.join(name);
        if path.exists() {
            std::fs::remove_file(&path)
                .with_context(|| format!("Не удалось удалить {}", path.display()))?;
        }
    }
    let mut leftovers = 0usize;
    if let Ok(entries) = std::fs::read_dir(dir) {
        leftovers = entries.count();
    }
    if leftovers == 0 {
        std::fs::remove_dir(dir)
            .with_context(|| format!("Не удалось удалить пустой каталог {}", dir.display()))?;
    }
    Ok(leftovers)
}

fn download(
    url: &str,
    expected_size: Option<u64>,
    expected_sha256: Option<&str>,
) -> Result<Vec<u8>> {
    ensure!(
        url.starts_with(RELEASE_DOWNLOAD_PREFIX),
        "Неожиданный адрес загрузки: разрешены только релизы Ubronies/arronax-colour"
    );
    let expected_sha = expected_sha256
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .context("В релизе нет SHA-256 для установщика — обновление отклонено")?;
    let expected_size =
        expected_size.context("В релизе нет размера установщика — обновление отклонено")?;
    ensure!(
        (64 * 1024..=MAX_SIZE).contains(&expected_size),
        "Недопустимый ожидаемый размер обновления"
    );
    let r = agent(180)
        .get(url)
        .call()
        .map_err(|_| anyhow::anyhow!("Не удалось загрузить обновление"))?;
    let status = r.status().as_u16();
    if status != 200 {
        bail!("GitHub вернул ошибку {status} при загрузке обновления");
    }
    let mut data = Vec::new();
    r.into_body()
        .into_reader()
        .take(MAX_SIZE + 1)
        .read_to_end(&mut data)
        .context("Загрузка прервалась")?;
    ensure!(
        data.len() as u64 == expected_size,
        "Размер скачанного обновления не совпал с заявленным в релизе"
    );
    ensure!(
        data.starts_with(b"MZ"),
        "Скачанный файл не является программой Windows"
    );
    let actual = sha256_hex(&data);
    ensure!(
        actual == expected_sha,
        "Контрольная сумма скачанного установщика не совпала с релизом"
    );
    Ok(data)
}

/// Аргументы тихой установки/обновления. `/AUTORESTART=1` заставляет установщик
/// запустить приложение после установки (см. [Run] в installer/arronax-colour.iss).
pub fn installer_args() -> [&'static str; 5] {
    [
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/CLOSEAPPLICATIONS",
        "/AUTORESTART=1",
    ]
}

/// Скачивает установщик, сверяет размер/SHA-256 из GitHub Release и только после
/// явного подтверждения пользователя запускает его. Неподписанный EXE не запускается
/// вслепую; релизы без установщика/контрольной суммы отклоняются.
pub fn download_and_install(info: &ReleaseInfo, confirm: impl FnOnce(&str) -> bool) -> Result<()> {
    let Some(url) = info.installer_url.as_deref() else {
        bail!("В релизе нет установщика — обновление отклонено (безопасность)");
    };
    let dir = std::env::temp_dir().join(format!("arronax-colour-update-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let data = download(url, info.installer_size, info.installer_sha256.as_deref())
        .context("Не удалось скачать или проверить установщик обновления")?;
    let setup = dir.join("ArronaxColour-Setup.exe");
    std::fs::write(&setup, &data)?;
    let warning = format!(
        "Установщик Arronax Colour {} скачан с GitHub и прошёл проверку размера и SHA-256.\n\nЦифровая подпись издателя отсутствует, поэтому Windows не может подтвердить автора файла. Запустить установщик?",
        info.version
    );
    if !confirm(&warning) {
        let _ = std::fs::remove_file(&setup);
        bail!("Обновление отменено пользователем");
    }
    let mut cmd = std::process::Command::new(&setup);
    cmd.args(installer_args());
    cmd.spawn()
        .context("Не удалось запустить установщик обновления")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
        assert!(!is_newer("v0.2.0-beta", "0.1.0"));
        assert!(!is_newer("мусор", "0.1.0"));
    }

    #[test]
    fn parses_public_release_and_picks_exe_asset() {
        let json = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/Ubronies/arronax-colour/releases/tag/v0.2.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "arronax-colour-0.2.0.zip", "browser_download_url": "https://github.com/Ubronies/arronax-colour/releases/download/v0.2.0/arronax-colour-0.2.0.zip"},
                {"name": "arronax-colour.exe", "browser_download_url": "https://github.com/Ubronies/arronax-colour/releases/download/v0.2.0/arronax-colour.exe"}
            ]
        }"#;
        let info = parse_latest(json).unwrap();
        assert_eq!(info.version, "0.2.0");
        assert_eq!(
            info.download_url.as_deref(),
            Some("https://github.com/Ubronies/arronax-colour/releases/download/v0.2.0/arronax-colour.exe")
        );
        assert_eq!(info.installer_url, None);
    }

    #[test]
    fn prefers_installer_asset_when_present() {
        let json = r#"{
            "tag_name": "v0.7.0",
            "html_url": "https://github.com/Ubronies/arronax-colour/releases/tag/v0.7.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "arronax-colour.exe", "browser_download_url": "https://github.com/Ubronies/arronax-colour/releases/download/v0.7.0/arronax-colour.exe"},
                {"name": "ArronaxColour-0.7.0.zip", "browser_download_url": "https://github.com/Ubronies/arronax-colour/releases/download/v0.7.0/ArronaxColour-0.7.0.zip"},
                {"name": "ArronaxColour-Setup-0.7.0.exe", "browser_download_url": "https://github.com/Ubronies/arronax-colour/releases/download/v0.7.0/ArronaxColour-Setup-0.7.0.exe"}
            ]
        }"#;
        let info = parse_latest(json).unwrap();
        assert_eq!(
            info.installer_url.as_deref(),
            Some("https://github.com/Ubronies/arronax-colour/releases/download/v0.7.0/ArronaxColour-Setup-0.7.0.exe")
        );
        assert!(is_installer_asset("ArronaxColour-Setup.exe"));
        assert!(!is_installer_asset("ArronaxColour-Setup.zip"));
        assert!(!is_installer_asset("ArronaxColour-Setup-.exe"));
        let args = installer_args();
        assert!(args.contains(&"/VERYSILENT"));
        assert!(args.contains(&"/SUPPRESSMSGBOXES"));
        assert!(args.contains(&"/NORESTART"));
        assert!(args.contains(&"/CLOSEAPPLICATIONS"));
        assert!(args.contains(&"/AUTORESTART=1"));
    }

    #[test]
    fn rejects_draft_and_prerelease() {
        let draft =
            r#"{"tag_name":"v1.0.0","html_url":"x","draft":true,"prerelease":false,"assets":[]}"#;
        assert!(parse_latest(draft).is_err());
        let pre = r#"{"tag_name":"v1.0.0-beta","html_url":"x","draft":false,"prerelease":true,"assets":[]}"#;
        assert!(parse_latest(pre).is_err());
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn migration_never_replaces_newer_or_unmarked_install() {
        let dir = std::env::temp_dir().join(format!(
            "arronax-migration-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let current = dir.join("portable.exe");
        assert!(migration_allowed("0.16.0", &current, &dir));
        std::fs::write(dir.join(EXE_ASSET), b"installed").unwrap();
        // Установка без метки (например, штатная Inno) — миграцию не делаем.
        assert!(!migration_allowed("0.16.0", &current, &dir));
        write_owned_marker(&dir, "0.15.0").unwrap();
        assert!(migration_allowed("0.16.0", &current, &dir));
        assert!(!migration_allowed("0.15.0", &current, &dir));
        assert!(!migration_allowed("0.14.0", &current, &dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn safe_cleanup_never_removes_foreign_files_or_recurses() {
        let dir = std::env::temp_dir().join(format!(
            "arronax-cleanup-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(safe_cleanup_install_dir(std::path::Path::new("relative")).is_err());
        // Без метки и вне штатной папки — отказ, файлы не трогаем.
        std::fs::write(dir.join(EXE_ASSET), b"exe").unwrap();
        assert!(safe_cleanup_install_dir(&dir).is_err());
        assert!(dir.join(EXE_ASSET).exists());
        write_owned_marker(&dir, "0.16.0").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("user-art.png"), b"art").unwrap();
        let leftovers = safe_cleanup_install_dir(&dir).unwrap();
        assert_eq!(leftovers, 1);
        assert!(!dir.join(EXE_ASSET).exists());
        assert!(!owned_marker_path(&dir).exists());
        assert!(dir.join("sub").join("user-art.png").exists());
        std::fs::remove_dir_all(&dir).unwrap();
        // Чистый owned-каталог удаляется только если опустел.
        let clean = std::env::temp_dir().join(format!("arronax-clean2-{}", std::process::id()));
        write_owned_marker(&clean, "0.16.0").unwrap();
        std::fs::write(clean.join(EXE_ASSET), b"exe").unwrap();
        assert_eq!(safe_cleanup_install_dir(&clean).unwrap(), 0);
        assert!(!clean.exists());
    }

    #[test]
    fn release_parses_digest_and_size_for_installer() {
        let json = r#"{
            "tag_name": "v0.16.0",
            "html_url": "https://github.com/Ubronies/arronax-colour/releases/tag/v0.16.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "ArronaxColour-Setup-0.16.0.exe", "browser_download_url": "https://github.com/Ubronies/arronax-colour/releases/download/v0.16.0/ArronaxColour-Setup-0.16.0.exe", "digest": "sha256:ABCDEF", "size": 12345}
            ]
        }"#;
        let info = parse_latest(json).unwrap();
        assert_eq!(info.installer_size, Some(12345));
        assert!(info.installer_sha256.is_none());
        assert!(download(
            "https://evil.example/setup.exe",
            Some(100_000),
            Some(&"a".repeat(64))
        )
        .is_err());
    }
}
