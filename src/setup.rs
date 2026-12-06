//! Getting the backend in place: everything Keyloom needs is downloaded into its own data folder
//! (`~/.local/share/keyloom`), nothing is installed system-wide.
//!
//! - `tools/OpenGK6X`   the OpenGK6X keyboard library (GitHub, GPL-3.0), driven through `bridge/gk6x_bridge.py`
//! - `tools/7zip`       a standalone 7-Zip (`7zz`, from the 7-Zip project's GitHub releases), used once to unpack
//!                      the official installer
//! - `vendor`           the keyboard model data and effect library, extracted from the official GK6X installer
//!                      (Epomaker download), or the lighter pixeltris/GK6X data set as an alternative
//! - `bridge`           the Python bridge and its hidraw shim (written from the copies built into this program)

use anyhow::{Context as _, Result, anyhow, bail};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

pub const OPENGK6X_REPO: &str = "AbdulWasayWk/OpenGK6X";
pub const PIXELTRIS_REPO: &str = "pixeltris/GK6X";
pub const SEVENZIP_REPO: &str = "ip7z/7zip";
pub const SEVENZIP_FALLBACK: &str = "https://github.com/ip7z/7zip/releases/download/26.06/7z2606-linux-x64.tar.xz";
pub const VENDOR_ZIP_URL: &str = "https://orders.epomaker.com/software/GK6X_Setup_8.0.7.zip";
const USER_AGENT: &str = "keyloom";

const BRIDGE_PY: &str = include_str!("../bridge/gk6x_bridge.py");
const SHIM_PY: &str = include_str!("../bridge/shim/hid.py");
const DRIVERS_PY: &str = include_str!("../bridge/shim/drivers.py");
const REDRAGON_PY: &str = include_str!("../bridge/shim/redragon_blobs.py");
const SOLAAR_PY: &str = include_str!("../bridge/shim/solaar_helper.py");

#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn new() -> Self {
        let root = std::env::var_os("KEYLOOM_HOME")
            .or_else(|| std::env::var_os("GK6X_STUDIO_HOME"))
            .map(PathBuf::from)
            .or_else(|| {
                let data = dirs::data_dir()?;
                let new = data.join("keyloom");
                // The app used to be called GK6X Studio: move its folder (backend, keyboard data, profiles).
                let old = data.join("gk6x-studio");
                if !new.exists() && old.is_dir() {
                    let _ = fs::rename(&old, &new);
                }
                Some(new)
            })
            .unwrap_or_else(|| PathBuf::from(".keyloom"));
        Self { root }
    }
    pub fn tools(&self) -> PathBuf {
        self.root.join("tools")
    }
    pub fn opengk6x(&self) -> PathBuf {
        self.tools().join("OpenGK6X")
    }
    pub fn sevenzip(&self) -> PathBuf {
        self.tools().join("7zip")
    }
    pub fn sevenzip_bin(&self) -> PathBuf {
        self.sevenzip().join("bin")
    }
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }
    pub fn vendor(&self) -> PathBuf {
        self.root.join("vendor")
    }
    pub fn bridge_dir(&self) -> PathBuf {
        self.root.join("bridge")
    }
    pub fn bridge_script(&self) -> PathBuf {
        self.bridge_dir().join("gk6x_bridge.py")
    }
    pub fn opengk6x_installed(&self) -> bool {
        self.opengk6x().join("opengk6x/device.py").is_file()
    }
    pub fn opengk6x_version(&self) -> Option<String> {
        fs::read_to_string(self.opengk6x().join(".gk6x-studio-version"))
            .ok()
            .map(|s| s.trim().to_string())
    }
    pub fn sevenzip_installed(&self) -> bool {
        self.sevenzip_bin().join("7z").exists()
    }
    /// The keyboard data folder the bridge should use: ours, else one OpenGK6X itself set up.
    pub fn vendor_ready(&self) -> bool {
        self.vendor().join("device/modellist.json").is_file()
            || dirs::data_dir()
                .map(|d| d.join("opengk6x/vendor/device/modellist.json").is_file())
                .unwrap_or(false)
    }
    pub fn vendor_has_library(&self) -> bool {
        self.vendor().join("res/data/le").is_dir()
    }

    /// Write the bridge (built into this binary) next to the tools, every start, so it matches the app.
    pub fn write_bridge(&self) -> Result<()> {
        let dir = self.bridge_dir();
        fs::create_dir_all(dir.join("shim"))?;
        write_if_changed(&self.bridge_script(), BRIDGE_PY)?;
        write_if_changed(&dir.join("shim/hid.py"), SHIM_PY)?;
        write_if_changed(&dir.join("shim/drivers.py"), DRIVERS_PY)?;
        write_if_changed(&dir.join("shim/redragon_blobs.py"), REDRAGON_PY)?;
        write_if_changed(&dir.join("shim/solaar_helper.py"), SOLAAR_PY)?;
        Ok(())
    }
}

fn write_if_changed(path: &Path, text: &str) -> Result<()> {
    if fs::read_to_string(path).map(|t| t == text).unwrap_or(false) {
        return Ok(());
    }
    fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

/// Progress of a running setup step, shared with the UI.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub step: String,
    pub done: u64,
    pub total: Option<u64>,
}

pub type SharedProgress = Arc<Mutex<Progress>>;

fn set_step(p: &SharedProgress, step: impl Into<String>) {
    let mut g = p.lock().unwrap();
    g.step = step.into();
    g.done = 0;
    g.total = None;
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .build()
        .into()
}

fn get_text(url: &str) -> Result<String> {
    let mut resp = agent()
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .with_context(|| format!("fetching {url}"))?;
    Ok(resp.body_mut().with_config().limit(4 << 20).read_to_string()?)
}

/// Download `url` to `dest` (via a .part file), reporting bytes to `progress`.
pub fn download(url: &str, dest: &Path, progress: &SharedProgress) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut resp = agent().get(url).call().with_context(|| format!("downloading {url}"))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    progress.lock().unwrap().total = total;
    let part = dest.with_extension("part");
    let mut out = fs::File::create(&part).with_context(|| format!("creating {}", part.display()))?;
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress.lock().unwrap().done = done;
    }
    out.flush()?;
    drop(out);
    if let Some(t) = total {
        if done != t {
            bail!("download of {url} was cut short ({done} of {t} bytes)");
        }
    }
    fs::rename(&part, dest)?;
    Ok(())
}

fn run(cmd: &mut Command) -> Result<()> {
    let out = cmd.output().with_context(|| format!("running {:?}", cmd.get_program()))?;
    if !out.status.success() {
        bail!(
            "{:?} failed: {}",
            cmd.get_program(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Unpack a tarball into a fresh temporary folder next to `final_dir`, returning the folder.
fn untar(archive: &Path, work: &Path, extra: &[&str]) -> Result<()> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work)?;
    let mut cmd = Command::new("tar");
    cmd.arg("-xf").arg(archive).arg("-C").arg(work);
    for e in extra {
        cmd.arg(e);
    }
    run(&mut cmd)
}

fn single_subdir(dir: &Path) -> Result<PathBuf> {
    let mut dirs = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.path());
    let first = dirs.next().ok_or_else(|| anyhow!("{} is empty", dir.display()))?;
    Ok(first)
}

fn replace_dir(new: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        fs::remove_dir_all(dest).with_context(|| format!("removing old {}", dest.display()))?;
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(new, dest).with_context(|| format!("moving into {}", dest.display()))
}

/// The newest commit on a GitHub repo's default branch (short sha), if GitHub answers.
pub fn latest_commit(repo: &str) -> Option<String> {
    let text = get_text(&format!("https://api.github.com/repos/{repo}/commits/HEAD")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["sha"].as_str().map(|s| s[..s.len().min(10)].to_string())
}

/// Download (or update) OpenGK6X from GitHub into tools/OpenGK6X.
pub fn install_opengk6x(paths: &Paths, progress: &SharedProgress) -> Result<String> {
    set_step(progress, "Checking the latest OpenGK6X version");
    let version = latest_commit(OPENGK6X_REPO).unwrap_or_else(|| "HEAD".into());
    set_step(progress, format!("Downloading OpenGK6X ({version})"));
    let archive = paths.downloads().join("OpenGK6X.tar.gz");
    let reference = if version == "HEAD" { "HEAD".to_string() } else { version.clone() };
    download(
        &format!("https://codeload.github.com/{OPENGK6X_REPO}/tar.gz/{reference}"),
        &archive,
        progress,
    )?;
    set_step(progress, "Unpacking OpenGK6X");
    let work = paths.tools().join(".opengk6x-new");
    untar(&archive, &work, &[])?;
    let top = single_subdir(&work)?;
    if !top.join("opengk6x/device.py").is_file() {
        bail!("the OpenGK6X download doesn't look right (no opengk6x/device.py)");
    }
    fs::write(top.join(".gk6x-studio-version"), &version)?;
    replace_dir(&top, &paths.opengk6x())?;
    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_file(&archive);
    Ok(version)
}

fn sevenzip_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "arm" => "arm",
        "x86" => "x86",
        _ => "x64",
    }
}

/// Download a standalone 7-Zip (7zz) from the 7-Zip project's GitHub releases into tools/7zip.
pub fn install_7zip(paths: &Paths, progress: &SharedProgress) -> Result<()> {
    set_step(progress, "Looking up the latest 7-Zip release");
    let wanted = format!("linux-{}.tar.xz", sevenzip_arch());
    let url = get_text(&format!("https://api.github.com/repos/{SEVENZIP_REPO}/releases/latest"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| {
            v["assets"].as_array()?.iter().find_map(|a| {
                let u = a["browser_download_url"].as_str()?;
                u.ends_with(&wanted).then(|| u.to_string())
            })
        })
        .unwrap_or_else(|| SEVENZIP_FALLBACK.to_string());
    set_step(progress, "Downloading 7-Zip");
    let archive = paths.downloads().join("7zip.tar.xz");
    download(&url, &archive, progress)?;
    set_step(progress, "Unpacking 7-Zip");
    let work = paths.tools().join(".7zip-new");
    untar(&archive, &work, &[])?;
    let exe = work.join("7zz");
    if !exe.is_file() {
        bail!("the 7-Zip download has no 7zz program in it");
    }
    let bin = work.join("bin");
    fs::create_dir_all(&bin)?;
    // OpenGK6X looks for `7z` on PATH
    std::os::unix::fs::symlink("../7zz", bin.join("7z"))?;
    replace_dir(&work, &paths.sevenzip())?;
    let _ = fs::remove_file(&archive);
    Ok(())
}

/// The official GK6X installer: downloaded from Epomaker unless already there.
pub fn download_vendor_installer(paths: &Paths, progress: &SharedProgress) -> Result<PathBuf> {
    let dest = paths.downloads().join("GK6X_Setup_8.0.7.zip");
    if dest.is_file() && fs::metadata(&dest)?.len() > 100 << 20 {
        return Ok(dest);
    }
    set_step(progress, "Downloading the official GK6X installer from Epomaker (144 MB)");
    download(VENDOR_ZIP_URL, &dest, progress)?;
    Ok(dest)
}

/// Lighter alternative: the vendor data shipped with pixeltris/GK6X (keyboard layouts for ~290 models,
/// no lighting-effect library).
pub fn install_pixeltris_data(paths: &Paths, progress: &SharedProgress) -> Result<usize> {
    set_step(progress, "Downloading keyboard layouts (pixeltris/GK6X)");
    let archive = paths.downloads().join("GK6X-pixeltris.tar.gz");
    download(
        &format!("https://codeload.github.com/{PIXELTRIS_REPO}/tar.gz/HEAD"),
        &archive,
        progress,
    )?;
    set_step(progress, "Unpacking keyboard layouts");
    let work = paths.root.join(".vendor-new");
    untar(&archive, &work, &["--wildcards", "*/Build/Data/device/*"])?;
    let data = single_subdir(&work)?.join("Build/Data");
    if !data.join("device/modellist.json").is_file() {
        bail!("the download has no keyboard model list");
    }
    let models = fs::read_dir(data.join("device"))?.count().saturating_sub(1);
    replace_dir(&data, &paths.vendor())?;
    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_file(&archive);
    Ok(models)
}

pub fn python() -> Option<(String, String)> {
    for exe in ["python3", "python"] {
        if let Ok(out) = Command::new(exe).arg("--version").output() {
            if out.status.success() {
                let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let v = if v.is_empty() { String::from_utf8_lossy(&out.stderr).trim().to_string() } else { v };
                return Some((exe.to_string(), v.replace("Python ", "")));
            }
        }
    }
    None
}

pub fn python_ok(version: &str) -> bool {
    let mut it = version.split('.').filter_map(|p| p.parse::<u32>().ok());
    matches!((it.next(), it.next()), (Some(3), Some(m)) if m >= 11) || version.starts_with("4")
}

/// udev rule that lets the logged-in user open the keyboards' configuration interface (only that one).
pub const UDEV_RULE: &str = r#"# Keyloom: let the logged-in user configure GK6X keyboards (configuration interface only)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1ea7", ATTRS{idProduct}=="0907", MODE="0660", TAG+="uaccess"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1ea7", ATTRS{idProduct}=="0067", MODE="0660", TAG+="uaccess"
# Royal Kludge and Redragon (SinoWealth) keyboards
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="258a", MODE="0660", TAG+="uaccess"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0103", MODE="0660", TAG+="uaccess"
"#;
