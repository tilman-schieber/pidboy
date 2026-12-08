//! Local file bridge for the browser editor. Compilation runs in WebAssembly.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};
use tiny_http::{Header, Method, Response, Server};

const INDEX_HTML: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/index.html"));
const AUTHORING_JS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/authoring.js"));
const LIBRARY_JS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/library.js"));
const WORKSPACE_JS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/workspace.js"));
const EDITOR_JS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/editor.js"));
const WASM_JS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg_pidc_wasm.js"));
const WASM_BIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg_pidc_wasm_bg.wasm"));

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid HTTP header")
}

pub fn serve(input: Option<&str>, port: u16, open: bool, grid: Option<u32>, strict: bool) -> i32 {
    if WASM_BIN.is_empty() || WASM_JS.is_empty() {
        eprintln!("error: browser editor assets are missing. Run scripts/build-editor.sh, then rebuild pidc");
        return 1;
    }
    let path = match input {
        Some(input) => match std::fs::canonicalize(input) {
            Ok(path) if path.is_file() => Some(path),
            Ok(_) => {
                eprintln!("error: `{input}` is not a file");
                return 1;
            }
            Err(err) => {
                eprintln!("error: cannot open `{input}`: {err}");
                return 1;
            }
        },
        None => None,
    };
    let server = match Server::http(("127.0.0.1", port)) {
        Ok(server) => server,
        Err(err) => {
            eprintln!("error: cannot bind 127.0.0.1:{port}: {err}");
            return 1;
        }
    };
    let url = format!("http://{}", server.server_addr());
    match input {
        Some(input) => eprintln!("serving {url} (editing {input})"),
        None => eprintln!("serving {url} (workspace)"),
    }
    eprintln!("press Ctrl-C to stop");
    if open {
        open_browser(&url);
    }

    for mut request in server.incoming_requests() {
        let host = request
            .headers()
            .iter()
            .find(|h| h.field.equiv("Host"))
            .map(|h| h.value.as_str().to_owned());
        if !host.as_deref().is_some_and(is_local_host) {
            // Reject DNS-rebinding requests that reach us under a foreign name.
            let _ = request.respond(text_error(403, "Forbidden host"));
            continue;
        }
        let response = match (
            request.method(),
            request.url().split('?').next().unwrap_or("/"),
        ) {
            (&Method::Get, "/") => asset(INDEX_HTML, "text/html; charset=utf-8"),
            (&Method::Get, "/editor.js") => asset(EDITOR_JS, "text/javascript"),
            (&Method::Get, "/workspace.js") => asset(WORKSPACE_JS, "text/javascript"),
            (&Method::Get, "/library.js") => asset(LIBRARY_JS, "text/javascript"),
            (&Method::Get, "/authoring.js") => asset(AUTHORING_JS, "text/javascript"),
            (&Method::Get, "/pkg/pidc_wasm.js") => asset(WASM_JS, "text/javascript"),
            (&Method::Get, "/pkg/pidc_wasm_bg.wasm") => asset(WASM_BIN, "application/wasm"),
            (&Method::Get, "/meta") => Response::from_string(
                json!({
                    "filename": input,
                    "grid": grid,
                    "strict": strict,
                })
                .to_string(),
            )
            .with_header(header("Content-Type", "application/json")),
            (&Method::Get, "/source") => match path.as_deref() {
                Some(path) => match std::fs::read_to_string(path) {
                    Ok(source) => Response::from_string(source)
                        .with_header(header("Content-Type", "text/plain; charset=utf-8")),
                    Err(err) => text_error(500, format!("Cannot read {}: {err}", path.display())),
                },
                None => text_error(404, "This workspace has no linked file"),
            },
            (&Method::Post, "/save") if path.is_none() => {
                text_error(404, "This workspace has no linked file")
            }
            (&Method::Post, "/save")
                if request.headers().iter().any(|h| {
                    h.field.equiv("Content-Type") && h.value.as_str() == "application/json"
                }) =>
            {
                match serde_json::from_reader::<_, Value>(request.as_reader()) {
                    Ok(body) => match (body["base"].as_str(), body["source"].as_str()) {
                        (Some(base), Some(source)) => {
                            match save(path.as_deref().unwrap(), base, source) {
                                Ok(Some(current)) => {
                                    Response::from_string(current).with_status_code(409)
                                }
                                Ok(None) => Response::from_data(Vec::new()).with_status_code(204),
                                Err(err) => text_error(
                                    500,
                                    format!("Cannot save {}: {err}", input.unwrap()),
                                ),
                            }
                        }
                        _ => text_error(400, "Expected base and source strings"),
                    },
                    Err(_) => text_error(400, "Invalid save request"),
                }
            }
            (&Method::Post, "/save") => text_error(415, "Expected application/json"),
            _ => text_error(404, "Not found"),
        };
        let _ = request.respond(response.with_header(header("Cache-Control", "no-store")));
    }
    0
}

/// Accept only loopback names, with or without a port.
fn is_local_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    matches!(name.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1")
}

fn asset(data: &[u8], mime: &str) -> Response<io::Cursor<Vec<u8>>> {
    Response::from_data(data).with_header(header("Content-Type", mime))
}

fn text_error(status: u16, message: impl Into<String>) -> Response<io::Cursor<Vec<u8>>> {
    Response::from_string(message).with_status_code(status)
}

/// Return the latest disk contents on conflict. Stage writes beside the file
/// so a failed write leaves the previous revision intact.
fn save(path: &Path, base: &str, source: &str) -> io::Result<Option<String>> {
    // A second pidboy process must recheck the path after the first one
    // releases the revision it opened, even if the inode was replaced.
    let revision = File::options().read(true).write(true).open(path)?;
    revision.lock()?;
    let current = std::fs::read_to_string(path)?;
    if current != base {
        return Ok(Some(current));
    }
    if source == base {
        return Ok(None);
    }

    let (staged, mut file) = StagedFile::create(path)?;
    file.set_permissions(std::fs::metadata(path)?.permissions())?;
    file.write_all(source.as_bytes())?;
    file.sync_all()?;
    drop(file);

    let current = std::fs::read_to_string(path)?;
    if current != base {
        return Ok(Some(current));
    }
    std::fs::rename(&staged.0, path)?;
    Ok(None)
}

struct StagedFile(PathBuf);

impl StagedFile {
    fn create(path: &Path) -> io::Result<(Self, File)> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let staged =
                path.with_file_name(format!(".pidboy-{}-{number}.tmp", std::process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&staged) {
                Ok(file) => return Ok((Self(staged), file)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn open_browser(url: &str) {
    let mut command = if cfg!(target_os = "windows") {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]);
        command
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    let url = url.to_string();
    std::thread::spawn(move || match command.arg(&url).status() {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("browser launcher exited with {status}. Open {url} manually"),
        Err(err) => eprintln!("could not open a browser: {err}. Open {url} manually"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_hosts_are_accepted() {
        for ok in ["127.0.0.1:8878", "localhost:1", "LOCALHOST", "[::1]:8878", "127.0.0.1"] {
            assert!(is_local_host(ok), "{ok}");
        }
        for bad in ["evil.example:8878", "127.0.0.1.evil.example", "localhost.evil", "", "[::2]:80"] {
            assert!(!is_local_host(bad), "{bad}");
        }
    }

    #[test]
    fn concurrent_saves_cannot_replace_the_same_revision_twice() {
        let (original, mut file) =
            StagedFile::create(&std::env::temp_dir().join("diagram.pid")).unwrap();
        file.write_all(b"original").unwrap();
        drop(file);

        let barrier = std::sync::Barrier::new(2);
        let (left, right) = std::thread::scope(|scope| {
            let left = scope.spawn(|| {
                barrier.wait();
                save(&original.0, "original", "left").unwrap()
            });
            let right = scope.spawn(|| {
                barrier.wait();
                save(&original.0, "original", "right").unwrap()
            });
            (left.join().unwrap(), right.join().unwrap())
        });

        let winner = std::fs::read_to_string(&original.0).unwrap();
        assert_ne!(left.is_none(), right.is_none());
        assert_eq!(left.or(right).as_deref(), Some(winner.as_str()));
        assert_eq!(
            save(&original.0, "original", "stale").unwrap(),
            Some(winner.clone())
        );
        assert_eq!(std::fs::read_to_string(&original.0).unwrap(), winner);
    }
}
