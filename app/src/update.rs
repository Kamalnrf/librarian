//! Updates. Librarian asks GitHub for its newest release when it opens and once a day. When one
//! is newer, the mark in the window's corner says so until it is acted on or closed. On a Mac, and
//! from an AppImage, Update downloads the release, checks it against the release's checksums and
//! puts it in place of this one, and Restart opens it. A .deb has to be installed as root, so
//! there Update copies the install command; Windows gets the installer.
//!
//! GitHub's address for the latest release redirects to that release's tag, so reading where it
//! points is the whole check: no API, no key and no rate limit.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::Duration,
};

use futures::{StreamExt, channel::mpsc};
#[cfg(target_os = "linux")]
use gpui::ClipboardItem;
use gpui::{App, AppContext, Context, Entity, Global};
use sha2::{Digest, Sha256};

const REPO: &str = "https://github.com/kamalnrf/librarian";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(target_os = "linux")]
const INSTALL: &str = "curl -fsSL https://raw.githubusercontent.com/kamalnrf/librarian/main/install.sh | sh";

/// What the mark says. Each version is the newer one it is about.
#[derive(Clone, PartialEq, Debug)]
pub enum Phase {
    /// Nothing.
    Quiet,
    Checking,
    /// Asked, and nothing is newer.
    Current,
    /// Asked, and GitHub did not answer.
    Unchecked,
    Out(String),
    /// How far, in percent.
    Downloading(String, u8),
    /// In place, and used once Librarian opens again.
    Ready(String),
    /// What went wrong, as it is said.
    Failed(String, &'static str),
    /// Given to you to install: the command was copied, or the installer is downloading.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Handed(String),
    /// This is the version that Restart opened.
    Updated,
}

pub struct Updates {
    pub phase: Phase,
    /// Whether the mark says what it is about, or is only the mark.
    pub open: bool,
    /// Counts changes of phase, so a timer set for one does not end a later one.
    n: u64,
}

struct Handle(Entity<Updates>);

impl Global for Handle {}

/// Where an update goes.
enum How {
    /// Downloads this release file and puts it at this path, in place of the running app.
    Swap(String, PathBuf),
    /// Librarian came some other way, such as a package, so it is updated that way.
    Elsewhere,
}

fn how() -> &'static How {
    static HOW: OnceLock<How> = OnceLock::new();
    HOW.get_or_init(|| {
        let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
        #[cfg(target_os = "macos")]
        {
            // The app is three folders above its binary: Librarian.app/Contents/MacOS/librarian-app.
            let app = std::env::current_exe().ok().and_then(|exe| exe.ancestors().nth(3).map(Path::to_path_buf));
            match app.filter(|app| app.extension().is_some_and(|ext| ext == "app")) {
                Some(app) => How::Swap(format!("Librarian-macos-{arch}.zip"), app),
                None => How::Elsewhere,
            }
        }
        #[cfg(target_os = "linux")]
        {
            match std::env::var_os("APPIMAGE") {
                Some(image) => How::Swap(format!("Librarian-linux-{arch}.AppImage"), image.into()),
                None => How::Elsewhere,
            }
        }
        #[cfg(windows)]
        {
            let _ = arch;
            How::Elsewhere
        }
    })
}

/// What the button that gets a newer version says.
pub fn update_label() -> &'static str {
    match how() {
        How::Swap(..) => "Update",
        How::Elsewhere if cfg!(target_os = "linux") => "Copy command",
        How::Elsewhere if cfg!(windows) => "Download",
        How::Elsewhere => "See release",
    }
}

/// What the mark says once a newer version has been handed over to be installed.
pub fn handed_words() -> &'static str {
    if cfg!(windows) { "Run the installer when it downloads" } else { "Copied. Paste it in a terminal." }
}

/// The running program's file. Once a package manager replaces it, Linux names it "… (deleted)".
fn this_program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.to_string_lossy().into_owned();
    Some(exe.strip_suffix(" (deleted)").unwrap_or(&exe).into())
}

/// Where a download waits, beside the app so it can be moved into place. What it replaced is kept
/// there until Librarian next opens, since the running app may still read from it.
fn staging(app: &Path) -> Option<PathBuf> {
    Some(app.parent()?.join(".librarian-update"))
}

/// Says that Restart put a new version in place, for the version that opens next.
fn restarted_file() -> Option<PathBuf> {
    dirs::config_dir().map(|config| config.join("Librarian/updated-from"))
}

fn agent(redirects: u32) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .max_redirects(redirects)
        .http_status_as_error(false)
        .user_agent(format!("Librarian/{VERSION}"))
        .timeout_connect(Some(Duration::from_secs(20)))
        .build();
    ureq::Agent::new_with_config(config)
}

/// The newest release's version, from where GitHub's latest release points.
fn latest() -> Result<String, String> {
    let response = agent(0).get(format!("{REPO}/releases/latest")).call().map_err(|e| e.to_string())?;
    let to = response.headers().get("location").and_then(|to| to.to_str().ok()).ok_or_else(|| format!("GitHub answered {}", response.status()))?;
    to.rsplit('/').next().and_then(|tag| tag.strip_prefix('v')).map(str::to_string).ok_or_else(|| format!("GitHub pointed to {to}"))
}

/// Whether version `a` comes after `b`, by its numbers.
fn newer(a: &str, b: &str) -> bool {
    let numbers = |v: &str| v.split('-').next().unwrap_or_default().split('.').map(|n| n.parse::<u64>().ok()).collect::<Option<Vec<_>>>();
    matches!((numbers(a), numbers(b)), (Some(a), Some(b)) if a > b)
}

/// Downloads a release file, checks it against the release's checksums and puts it in place of
/// the app. Says how far it is as it goes. An error is what to say, and what happened, for the log.
fn fetch(version: &str, asset: &str, app: &Path, progress: impl Fn(u8)) -> Result<(), (&'static str, String)> {
    let base = format!("{REPO}/releases/download/v{version}");
    let fail = |what: &str, e: String| (if what == "install" { "Couldn't install" } else { "Couldn't download" }, e);
    let get = |name: &str| {
        let response = agent(10).get(format!("{base}/{name}")).call().map_err(|e| e.to_string())?;
        match response.status().is_success() {
            true => Ok(response),
            false => Err(format!("GitHub answered {} for {name}", response.status())),
        }
    };
    let sums = get("SHA256SUMS").and_then(|mut response| response.body_mut().read_to_string().map_err(|e| e.to_string())).map_err(|e| fail("download", e))?;
    let want = sums
        .lines()
        .find_map(|line| line.split_once(char::is_whitespace).filter(|(_, name)| name.trim().trim_start_matches('*') == asset).map(|(sum, _)| sum.to_string()))
        .ok_or_else(|| fail("download", format!("The release's checksums do not list {asset}")))?;
    let stage = staging(app).ok_or_else(|| fail("install", format!("{} is not in a folder", app.display())))?;
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| fail("install", format!("{}: {e}", stage.display())))?;
    let file = stage.join(asset);
    let mut response = get(asset).map_err(|e| fail("download", e))?;
    let total = response.body().content_length().filter(|total| *total > 0);
    let mut body = response.body_mut().as_reader();
    let mut out = fs::File::create(&file).map_err(|e| fail("install", format!("{}: {e}", file.display())))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    let (mut got, mut said) = (0u64, 0u8);
    loop {
        let n = body.read(&mut buffer).map_err(|e| fail("download", e.to_string()))?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        out.write_all(&buffer[..n]).map_err(|e| fail("install", e.to_string()))?;
        got += n as u64;
        if let Some(total) = total {
            let now = (got * 100 / total).min(99) as u8;
            if now != said {
                said = now;
                progress(now);
            }
        }
    }
    out.flush().map_err(|e| fail("install", e.to_string()))?;
    drop(out);
    if hex::encode(hash.finalize()) != want {
        return Err(fail("download", format!("{asset} does not match the release's checksum")));
    }
    put_in_place(&file, app, &stage).map_err(|e| fail("install", e))?;
    progress(100);
    Ok(())
}

/// Moves what was downloaded to where the app is. The app it replaces goes to the staging folder.
#[cfg(target_os = "macos")]
fn put_in_place(download: &Path, app: &Path, stage: &Path) -> Result<(), String> {
    let unpacked = stage.join("unpacked");
    let out = Command::new("ditto").arg("-xk").arg(download).arg(&unpacked).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("ditto: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let new = unpacked.join("Librarian.app");
    if !new.join("Contents/MacOS/librarian-app").is_file() {
        return Err("The download has no Librarian.app in it".into());
    }
    let old = stage.join("Librarian.app");
    fs::rename(app, &old).map_err(|e| format!("{}: {e}", app.display()))?;
    if let Err(e) = fs::rename(&new, app) {
        let _ = fs::rename(&old, app);
        return Err(format!("{}: {e}", app.display()));
    }
    Ok(())
}

/// An AppImage is one file. The running one stays readable after another takes its name.
#[cfg(not(target_os = "macos"))]
fn put_in_place(download: &Path, app: &Path, _: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(download, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    fs::rename(download, app).map_err(|e| format!("{}: {e}", app.display()))
}

/// The version of the `librarian` command beside this program, which a package manager updates
/// along with the app.
#[cfg(target_os = "linux")]
fn installed() -> Option<String> {
    let cli = this_program()?.with_file_name("librarian");
    let out = Command::new(cli).arg("--version").output().ok()?;
    String::from_utf8(out.stdout).ok()?.split_whitespace().nth(1).map(str::to_string)
}

impl Updates {
    /// Starts asking for updates, now and once a day, and says so when this is a version that
    /// Restart opened.
    pub fn init(cx: &mut App) {
        let restarted = restarted_file()
            .and_then(|file| {
                let from = fs::read_to_string(&file).ok()?;
                let _ = fs::remove_file(&file);
                Some(from.trim() != VERSION)
            })
            .unwrap_or(false);
        if let How::Swap(_, app) = how() {
            if let Some(stage) = staging(app) {
                let _ = fs::remove_dir_all(stage);
            }
        }
        let updates = cx.new(|cx| {
            let mut this = Updates { phase: Phase::Quiet, open: true, n: 0 };
            if restarted {
                this.set(Phase::Updated, true, cx);
                this.quiet_after(Duration::from_secs(8), cx);
            }
            this
        });
        cx.set_global(Handle(updates.clone()));
        cx.spawn(async move |cx| {
            loop {
                if updates.update(cx, |this, cx| this.check(false, cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(24 * 60 * 60)).await;
            }
        })
        .detach();
    }

    pub fn get(cx: &App) -> Entity<Updates> {
        cx.global::<Handle>().0.clone()
    }

    fn set(&mut self, phase: Phase, open: bool, cx: &mut Context<Self>) {
        self.phase = phase;
        self.open = open;
        self.n += 1;
        cx.notify();
    }

    /// Goes quiet after a while, unless something else is said first.
    fn quiet_after(&mut self, after: Duration, cx: &mut Context<Self>) {
        let n = self.n;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update(cx, |this, cx| {
                if this.n == n {
                    this.set(Phase::Quiet, true, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks GitHub for the newest release. Asked for, it says what it found; otherwise only a
    /// newer version is worth saying.
    pub fn check(&mut self, asked: bool, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Checking => return,
            // Something is already under way: asking again shows it.
            Phase::Downloading(..) | Phase::Ready(_) | Phase::Handed(_) => {
                if asked {
                    self.open = true;
                    cx.notify();
                }
                return;
            }
            _ => {}
        }
        if asked {
            self.set(Phase::Checking, true, cx);
        }
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { latest() }).await;
            this.update(cx, |this, cx| this.found(found, asked, cx)).ok();
        })
        .detach();
    }

    fn found(&mut self, found: Result<String, String>, asked: bool, cx: &mut Context<Self>) {
        if let Err(e) = &found {
            eprintln!("Librarian could not check for updates: {e}");
        }
        // Update was clicked while it asked.
        if matches!(self.phase, Phase::Downloading(..) | Phase::Ready(_) | Phase::Handed(_)) {
            return;
        }
        match found {
            Ok(version) if newer(&version, VERSION) => {
                let told = matches!(&self.phase, Phase::Out(v) | Phase::Failed(v, _) if *v == version);
                // A version that was closed to the mark stays that way until it is asked about.
                match (told, asked) {
                    (true, false) => {}
                    _ => self.set(Phase::Out(version), true, cx),
                }
            }
            _ if !asked => {}
            Ok(_) => {
                self.set(Phase::Current, true, cx);
                self.quiet_after(Duration::from_secs(5), cx);
            }
            Err(_) => self.set(Phase::Unchecked, true, cx),
        }
    }

    /// Gets the newer version.
    pub fn update(&mut self, cx: &mut Context<Self>) {
        let (Phase::Out(version) | Phase::Failed(version, _)) = self.phase.clone() else { return };
        match how() {
            How::Swap(asset, app) => self.download(version, asset.clone(), app.clone(), cx),
            How::Elsewhere => self.hand_over(version, cx),
        }
    }

    /// A package is installed as root, so the install command is copied to run in a terminal.
    #[cfg(target_os = "linux")]
    fn hand_over(&mut self, version: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(INSTALL.into()));
        self.set(Phase::Handed(version.clone()), true, cx);
        self.watch(version, cx);
    }

    /// A Librarian that was not opened from Librarian.app, such as one being worked on, shows the
    /// release instead.
    #[cfg(target_os = "macos")]
    fn hand_over(&mut self, version: String, cx: &mut Context<Self>) {
        cx.open_url(&format!("{REPO}/releases/tag/v{version}"));
        self.set(Phase::Quiet, true, cx);
    }

    #[cfg(windows)]
    fn hand_over(&mut self, version: String, cx: &mut Context<Self>) {
        cx.open_url(&format!("{REPO}/releases/download/v{version}/Librarian-windows-x64-setup.exe"));
        self.set(Phase::Handed(version), true, cx);
    }

    fn download(&mut self, version: String, asset: String, app: PathBuf, cx: &mut Context<Self>) {
        self.set(Phase::Downloading(version.clone(), 0), true, cx);
        // After a moment it is only the mark, whose panes light up as the download goes.
        let n = self.n;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            this.update(cx, |this, cx| {
                if matches!(this.phase, Phase::Downloading(..)) && this.n == n {
                    this.open = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        let (said, mut heard) = mpsc::unbounded();
        let name = version.clone();
        std::thread::spawn(move || {
            let done = fetch(&name, &asset, &app, |at| {
                let _ = said.unbounded_send(Ok(at));
            });
            let _ = said.unbounded_send(Err(done));
        });
        cx.spawn(async move |this, cx| {
            let mut ended = Err(("Couldn't download", "The download stopped".to_string()));
            while let Some(heard) = heard.next().await {
                match heard {
                    Ok(at) => {
                        let going = this.update(cx, |this, cx| {
                            if let Phase::Downloading(_, was) = &mut this.phase {
                                *was = at;
                                cx.notify();
                            }
                        });
                        if going.is_err() {
                            return;
                        }
                    }
                    Err(done) => {
                        ended = done;
                        break;
                    }
                }
            }
            this.update(cx, |this, cx| match ended {
                Ok(()) => this.set(Phase::Ready(version), true, cx),
                Err((said, why)) => {
                    eprintln!("Librarian could not update to {version}: {why}");
                    this.set(Phase::Failed(version, said), true, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Waits for the copied command to be run, then offers Restart.
    #[cfg(target_os = "linux")]
    fn watch(&mut self, version: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // For half an hour, every two seconds.
            for _ in 0..900 {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let now = cx.background_spawn(async { installed() }).await;
                let still = this.update(cx, |this, cx| {
                    let waiting = matches!(&this.phase, Phase::Handed(v) if *v == version);
                    if waiting && now.as_deref() == Some(version.as_str()) {
                        this.set(Phase::Ready(version.clone()), true, cx);
                        return false;
                    }
                    waiting
                });
                if !still.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Quits and opens the version that is now in place.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Ready(_)) {
            return;
        }
        let again: Vec<String> = match how() {
            #[cfg(target_os = "macos")]
            How::Swap(_, app) => vec!["open".into(), app.display().to_string()],
            // An AppImage runs from a folder that goes away when it quits, so it is opened again
            // from its file.
            #[cfg(not(target_os = "macos"))]
            How::Swap(_, app) => vec![app.display().to_string()],
            How::Elsewhere => match this_program() {
                Some(program) => vec![program.display().to_string()],
                None => return,
            },
        };
        if let Some(file) = restarted_file() {
            let _ = file.parent().map(fs::create_dir_all);
            let _ = fs::write(file, VERSION);
        }
        // Waits for this process to end, so the new one can take the relay's port.
        #[cfg(unix)]
        let started = Command::new("/bin/sh")
            .arg("-c")
            .arg("while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; shift; exec \"$@\"")
            .arg("sh")
            .arg(std::process::id().to_string())
            .args(&again)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        #[cfg(windows)]
        let started = Command::new(&again[0]).spawn();
        match started {
            Ok(_) => cx.quit(),
            Err(e) => eprintln!("Librarian could not restart: {e}"),
        }
    }

    /// Closes what the mark says. What is still to be done stays as the mark.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Out(_) | Phase::Failed(..) | Phase::Downloading(..) => {
                self.open = false;
                cx.notify();
            }
            _ => self.set(Phase::Quiet, true, cx),
        }
    }

    /// Clicking the mark shows or hides what it says.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        cx.notify();
    }

    /// What changed in this version.
    pub fn notes(&mut self, cx: &mut Context<Self>) {
        cx.open_url(&format!("{REPO}/releases/tag/v{VERSION}"));
        self.set(Phase::Quiet, true, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(newer("0.10.0", "0.9.0"));
        assert!(newer("0.3.0", "0.2.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.2.0", "0.10.0"));
        assert!(!newer("0.3.0-beta", "0.3.0"));
        assert!(!newer("latest", "0.2.0"));
    }
}
