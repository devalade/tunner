//! Minimal Chrome DevTools Protocol client: one browser process, many page sessions.
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    os::fd::{AsRawFd, OwnedFd},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::unix::pipe,
    process::{Child, Command},
    sync::{mpsc, oneshot},
};

type Replies = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;
type Sessions = Arc<Mutex<HashMap<String, mpsc::UnboundedSender<Value>>>>;

pub struct Browser {
    out: mpsc::UnboundedSender<String>,
    replies: Replies,
    sessions: Sessions,
    next: AtomicU64,
    child: Mutex<Child>,
}

const FLAGS: [&str; 14] = [
    "--remote-debugging-pipe",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-background-networking",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--disable-component-update",
    "--disable-default-apps",
    "--disable-extensions",
    "--disable-sync",
    "--disable-gpu",
    "--hide-scrollbars",
    "--mute-audio",
];

impl Browser {
    /// The browser talks over a pipe, so it exits by itself when this process ends for any
    /// reason. It keeps its profile in memory and leaves no files behind.
    pub async fn launch(binary: &Path) -> Result<Arc<Self>> {
        let (input, ours_out) = std::io::pipe()?;
        let (ours_in, output) = std::io::pipe()?;
        let (input, output) = (OwnedFd::from(input), OwnedFd::from(output));
        let (read, write) = (input.as_raw_fd(), output.as_raw_fd());
        let mut command = Command::new(binary);
        command.args(FLAGS).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command.kill_on_drop(true);
        // SAFETY: only async-signal-safe calls run between fork and exec. The descriptors are
        // first moved above 4 so that neither copy can overwrite the other.
        unsafe {
            command.pre_exec(move || {
                let high_read = libc::fcntl(read, libc::F_DUPFD_CLOEXEC, 10);
                let high_write = libc::fcntl(write, libc::F_DUPFD_CLOEXEC, 10);
                if high_read < 0 || high_write < 0 || libc::dup2(high_read, 3) < 0 || libc::dup2(high_write, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().with_context(|| format!("cannot start {}", binary.display()))?;
        drop((input, output));
        for fd in [OwnedFd::from(ours_out.try_clone()?), OwnedFd::from(ours_in.try_clone()?)] {
            // SAFETY: `fd` is an open pipe owned here; the flag applies to the shared description.
            if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        let mut sink = pipe::Sender::from_owned_fd(ours_out.into())?;
        let mut stream = BufReader::with_capacity(1 << 16, pipe::Receiver::from_owned_fd(ours_in.into())?);
        let (out, mut queue) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(message) = queue.recv().await {
                let mut bytes = message.into_bytes();
                bytes.push(0);
                if sink.write_all(&bytes).await.is_err() {
                    break;
                }
            }
        });
        let (replies, sessions) = (Replies::default(), Sessions::default());
        let (r, s) = (replies.clone(), sessions.clone());
        tokio::spawn(async move {
            let mut message = vec![];
            while let Ok(1..) = stream.read_until(0, &mut message).await {
                let parsed = serde_json::from_slice::<Value>(message.strip_suffix(&[0]).unwrap_or(&message));
                message.clear();
                let Ok(value) = parsed else { continue };
                if let Some(id) = value["id"].as_u64() {
                    if let Some(reply) = r.lock().unwrap().remove(&id) {
                        let _ = reply.send(value);
                    }
                } else if let Some(session) = value["sessionId"].as_str()
                    && let Some(events) = s.lock().unwrap().get(session)
                {
                    let _ = events.send(value);
                }
            }
            // The browser is gone: dropping the senders fails every pending call.
            r.lock().unwrap().clear();
            s.lock().unwrap().clear();
        });
        let next = AtomicU64::new(1);
        Ok(Arc::new(Self { out, replies, sessions, next, child: Mutex::new(child) }))
    }

    pub async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        self.replies.lock().unwrap().insert(id, reply);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.out.send(message.to_string()).context("browser is gone")?;
        let mut answer = answer.await.context("browser is gone")?;
        if let Some(error) = answer.get("error") {
            return Err(anyhow!("{method}: {}", error["message"].as_str().unwrap_or("failed")));
        }
        Ok(answer["result"].take())
    }

    pub async fn page(self: &Arc<Self>) -> Result<Page> {
        let context = self.call(None, "Target.createBrowserContext", json!({})).await?;
        let context = context["browserContextId"].as_str().unwrap_or_default().to_owned();
        let params = json!({
            "url": "about:blank", "browserContextId": context, "width": 1280, "height": 800,
        });
        let target = self.call(None, "Target.createTarget", params).await?;
        let params = json!({ "targetId": target["targetId"], "flatten": true });
        let attached = self.call(None, "Target.attachToTarget", params).await?;
        let session = attached["sessionId"].as_str().unwrap_or_default().to_owned();
        let (sender, events) = mpsc::unbounded_channel();
        self.sessions.lock().unwrap().insert(session.clone(), sender);
        let page = Page { browser: self.clone(), context, session, screen: [0, 0], events };
        page.call("Runtime.enable", json!({})).await?;
        page.call("Runtime.addBinding", json!({ "name": "__tunnerSend" })).await?;
        page.call("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await?;
        let media = json!({ "features": [{ "name": "prefers-reduced-motion", "value": "reduce" }] });
        page.call("Emulation.setEmulatedMedia", media).await?;
        Ok(page)
    }

    pub async fn close(&self) {
        let _ = self.child.lock().unwrap().start_kill();
        for _ in 0..50 {
            if matches!(self.child.lock().unwrap().try_wait(), Ok(Some(_))) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
}

pub struct Page {
    browser: Arc<Browser>,
    context: String,
    session: String,
    screen: [u32; 2],
    pub events: mpsc::UnboundedReceiver<Value>,
}

impl Page {
    pub async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.browser.call(Some(&self.session), method, params).await
    }

    pub async fn resize(&mut self, screen: [u32; 2]) -> Result<()> {
        if self.screen != screen {
            let [width, height] = screen;
            let params = json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false });
            self.call("Emulation.setDeviceMetricsOverride", params).await?;
            self.screen = screen;
        }
        Ok(())
    }

    pub async fn close(self) {
        self.browser.sessions.lock().unwrap().remove(&self.session);
        let params = json!({ "browserContextId": self.context });
        let _ = self.browser.call(None, "Target.disposeBrowserContext", params).await;
    }
}

/// `TUNNER_BROWSER`, then the newest Playwright headless shell on this machine.
pub fn find_browser() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("TUNNER_BROWSER") {
        return Ok(path.into());
    }
    let home = PathBuf::from(std::env::var("HOME").context("HOME is not set")?);
    let mut found = vec![];
    for cache in ["Library/Caches/ms-playwright", ".cache/ms-playwright"] {
        for build in std::fs::read_dir(home.join(cache)).into_iter().flatten().flatten() {
            let name = build.file_name().to_string_lossy().into_owned();
            let Some(revision) = name.strip_prefix("chromium_headless_shell-") else { continue };
            for dir in std::fs::read_dir(build.path()).into_iter().flatten().flatten() {
                for binary in ["chrome-headless-shell", "headless_shell"] {
                    let path = dir.path().join(binary);
                    if path.is_file() {
                        found.push((revision.parse::<u32>().unwrap_or(0), path));
                    }
                }
            }
        }
    }
    found.sort();
    found.pop().map(|(_, path)| path).ok_or_else(|| {
        anyhow!("no browser found; run `bunx playwright install chromium-headless-shell` or set TUNNER_BROWSER")
    })
}
