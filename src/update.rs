//! Проверка и установка обновлений из публичных GitHub Releases.
//! Токены не используются: репозиторий и релизы открыты.

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

pub const REPO: &str = "Ubronies/arronax-colour";
const EXE_ASSET: &str = "arronax-colour.exe";
const MAX_SIZE: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseInfo {
    pub version: String,
    pub html_url: String,
    pub download_url: Option<String>,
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
    Ok(ReleaseInfo {
        version,
        html_url: r.html_url,
        download_url,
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

/// Скачивает `arronax-colour.exe` и запускает скрытый скрипт замены после выхода приложения.
pub fn download_and_install(info: &ReleaseInfo) -> Result<()> {
    let url = info
        .download_url
        .as_deref()
        .context("В релизе нет файла arronax-colour.exe")?;
    ensure!(
        url.starts_with("https://github.com/"),
        "Неожиданный адрес загрузки"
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
        data.len() as u64 > 64 * 1024 && data.len() as u64 <= MAX_SIZE,
        "Недопустимый размер обновления"
    );
    ensure!(
        data.starts_with(b"MZ"),
        "Скачанный файл не является программой Windows"
    );

    let current = std::env::current_exe().context("Не удалось определить путь к программе")?;
    let dir = std::env::temp_dir().join(format!("arronax-colour-update-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let new_exe = dir.join(EXE_ASSET);
    std::fs::write(&new_exe, &data)?;
    let script_path = dir.join("install.ps1");
    let quote = |p: &PathBuf| p.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference = 'SilentlyContinue'\r\n\
         Wait-Process -Id {pid} -Timeout 60\r\n\
         Start-Sleep -Milliseconds 400\r\n\
         $new = '{new}'\r\n\
         $cur = '{cur}'\r\n\
         $copied = $false\r\n\
         try {{ Copy-Item -LiteralPath $new -Destination $cur -Force -ErrorAction Stop; $copied = $true }} catch {{}}\r\n\
         if ($copied) {{ Start-Process -FilePath $cur }} else {{ Start-Process -FilePath $new }}\r\n\
         if ($copied) {{ Remove-Item -LiteralPath $new -Force }}\r\n\
         Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\r\n\
         Remove-Item -LiteralPath (Split-Path $PSCommandPath) -Force -ErrorAction SilentlyContinue\r\n",
        pid = std::process::id(),
        new = quote(&new_exe),
        cur = quote(&current),
    );
    std::fs::write(&script_path, script)?;
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-WindowStyle",
        "Hidden",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&script_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.spawn()
        .context("Не удалось запустить установку обновления")?;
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
