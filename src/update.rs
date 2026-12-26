use crate::{locale::tr, ui::edit};
use anyhow::{Context, Result, bail, ensure};
use ring::{digest, signature};
use semver::Version;
use serde_json::Value;
use std::{
    io::{Read, Seek, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const KEY: &[u8] = include_bytes!("../packaging/update.der");
const API: &str = "repos/Anerson-Auf/RustTranslate/releases";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX: u64 = 64 << 20;

struct Release {
    version: Version,
    setup: u64,
    signature: u64,
}
fn version(tag: &str) -> Result<Option<Version>> {
    let v = Version::parse(
        tag.strip_prefix('v')
            .context(tr("Missing release version", "Тег без версии"))?,
    )?;
    Ok((v.pre.is_empty() && v.build.is_empty() && v > Version::parse(CURRENT)?).then_some(v))
}
fn verify(v: &Version, bytes: &[u8], sig: &[u8]) -> Result<()> {
    let digest = digest::digest(&digest::SHA256, bytes);
    let hash = digest
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let message = format!("RustTranslate/windows-x64/{v}/{hash}");
    signature::UnparsedPublicKey::new(&signature::RSA_PKCS1_2048_8192_SHA256, KEY)
        .verify(message.as_bytes(), sig)
        .map_err(|_| {
            anyhow::anyhow!(tr(
                "Invalid update signature",
                "Неверная подпись обновления"
            ))
        })
}
fn download(id: Option<u64>, limit: u64) -> Result<Vec<u8>> {
    let exe = PathBuf::from(
        std::env::var_os("ProgramFiles")
            .context(tr("Program Files unavailable", "Не найден Program Files"))?,
    )
    .join(r"GitHub CLI\gh.exe");
    let mut cmd = Command::new(exe);
    cmd.env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .args(["api", "--hostname", "github.com"])
        .creation_flags(0x08000000);
    if let Some(id) = id {
        cmd.args(["-H", "Accept: application/octet-stream"])
            .arg(format!("{API}/assets/{id}"));
    } else {
        cmd.arg(format!("{API}/latest"));
    }
    let mut file = tempfile::tempfile()?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(file.try_clone()?)
        .spawn()
        .context(tr(
            "Install GitHub CLI to check for updates",
            "Установите GitHub CLI для обновлений",
        ))?;
    let start = Instant::now();
    loop {
        if let Some(code) = child.try_wait()? {
            ensure!(
                code.success(),
                tr(
                    "Check your GitHub access with gh auth status",
                    "Проверьте доступ через gh auth status"
                )
            );
            break;
        }
        if file.metadata()?.len() > limit
            || start.elapsed() > Duration::from_secs(if limit == MAX { 180 } else { 20 })
        {
            let _ = child.kill();
            let _ = child.wait();
            bail!(tr("Download interrupted", "Загрузка прервана"))
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    file.rewind()?;
    let mut data = Vec::new();
    file.take(limit + 1).read_to_end(&mut data)?;
    ensure!(
        !data.is_empty() && data.len() as u64 <= limit,
        tr("Invalid file size", "Неверный размер файла")
    );
    Ok(data)
}
fn check() -> Result<Option<Release>> {
    if let Some(dir) = staging()
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("RustTranslate-") && name.ends_with(".exe") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let data: Value = serde_json::from_slice(&download(None, 2 << 20)?)?;
    ensure!(
        data["draft"] == false && data["prerelease"] == false,
        tr("No stable release", "Нет стабильной версии")
    );
    let Some(v) = version(
        data["tag_name"]
            .as_str()
            .context(tr("Missing version", "Нет версии"))?,
    )?
    else {
        return Ok(None);
    };
    let find = |name: &str| {
        data["assets"]
            .as_array()?
            .iter()
            .find(|row| row["state"] == "uploaded" && row["name"] == name)?["id"]
            .as_u64()
    };
    let name = format!("RustTranslate-{v}-windows-x64-setup.exe");
    Ok(Some(Release {
        version: v,
        setup: find(&name).context(tr("Missing installer", "Нет установщика"))?,
        signature: find(&format!("{name}.sig")).context(tr("Missing signature", "Нет подписи"))?,
    }))
}
fn staging() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"RustTranslate\Updates"))
}
fn install(release: Release) -> Result<()> {
    let sig = download(Some(release.signature), 1024)?;
    let data = download(Some(release.setup), MAX)?;
    verify(&release.version, &data, &sig)?;
    let staging = staging().context(tr("Update folder unavailable", "Нет папки обновлений"))?;
    std::fs::create_dir_all(&staging)?;
    let mut file = tempfile::Builder::new()
        .prefix("RustTranslate-")
        .suffix(".exe")
        .tempfile_in(staging)?;
    file.write_all(&data)?;
    file.flush()?;
    let path = file.into_temp_path();
    let dir = std::env::current_exe()?
        .parent()
        .context(tr("Missing folder", "Нет папки"))?
        .to_owned();
    Command::new(&path)
        .args(["/SILENT", "/NORESTART", "/RELAUNCH"])
        .arg(format!("/DIR={}", dir.display()))
        .spawn()
        .context(tr(
            "Could not start the installer",
            "Не удалось запустить установщик",
        ))?;
    std::process::exit(0)
}

type Response = Result<Option<Release>>;
#[derive(Default)]
pub struct Updater {
    request: Option<mpsc::Receiver<Response>>,
    available: Option<Release>,
    manual: bool,
}
impl Updater {
    pub fn refresh_label(&self) {
        if let Some(release) = &self.available {
            edit(|v| v.update = format!("{} {}", tr("Install", "Установить"), release.version));
        }
    }
    pub fn start(&mut self, manual: bool) {
        if self.request.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.request = Some(rx);
        self.manual = manual;
        let release = self.available.take();
        if manual {
            edit(|v| {
                v.update = if release.is_some() {
                    tr("Downloading update…", "Загрузка обновления…")
                } else {
                    tr("Checking…", "Проверка…")
                }
                .into()
            })
        }
        std::thread::spawn(move || {
            let _ = tx.send(if let Some(release) = release {
                install(release).map(|_| None)
            } else {
                check()
            });
        });
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.request else {
            return false;
        };
        let Ok(result) = rx.try_recv() else {
            return false;
        };
        self.request = None;
        edit(|v| match result {
            Ok(Some(release)) => {
                v.update = format!("{} {}", tr("Install", "Установить"), release.version);
                self.available = Some(release);
            }
            Ok(None) if self.manual => {
                v.update = tr("You’re up to date", "Установлена последняя версия").into()
            }
            Err(e) if self.manual => {
                v.update = tr("Check again", "Повторить проверку").into();
                v.status = e.to_string()
            }
            _ => {}
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_new_stable_tags() {
        for s in ["v0.0.0", "v999.0.0-beta.1", "v999.0.0+build"] {
            assert!(version(s).unwrap().is_none())
        }
        assert!(version("v999.0.0").unwrap().is_some());
        assert!(version("v999.0.0/evil").is_err());
    }
    #[test]
    fn signature_binds_version_and_installer() {
        let sig = include_bytes!("../packaging/fixture.sig");
        let v = Version::new(0, 0, 0);
        verify(&v, KEY, sig).unwrap();
        assert!(verify(&v, b"other", sig).is_err());
        assert!(verify(&Version::new(0, 0, 1), KEY, sig).is_err());
    }
}
