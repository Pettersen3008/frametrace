// SPDX-License-Identifier: MIT

//! The `frametrace` command: a settings page for the layer.
//!
//! `frametrace settings` serves a page on this machine that edits the settings file, and
//! `frametrace toggle` hides or shows the HUD. The layer looks at the settings a few times a
//! second while a game runs, so both change the HUD of a running game. The two programs share
//! nothing but files, which is also what lets a desktop hotkey drive the HUD in any game.
//!
//! # Security
//!
//! The server can overwrite one file, so it must only do so for the page it served. It listens on
//! the loopback address only. Every request to its API has to carry a token that is created at
//! start-up and handed to the page in the part of the address that browsers keep to themselves,
//! and has to name this server in its `Host` header. A page on another site can therefore neither
//! reach the API directly nor by pointing a host name at this machine.

#![forbid(unsafe_code)]

#[path = "../paths.rs"]
mod paths;

use std::{
    env, fs,
    io::{
        self,
        Read,
        Write, //
    },
    net::{
        Ipv4Addr,
        TcpListener,
        TcpStream, //
    },
    os::unix::fs::OpenOptionsExt,
    path::{
        Path,
        PathBuf, //
    },
    process::{
        Command,
        ExitCode, //
    },
    thread,
    time::{
        Duration,
        Instant, //
    },
};

/// The page, compiled into the command so that it is a single file to install.
const PAGE: &str = include_str!("../../settings/index.html");

/// The request header that carries the token.
const TOKEN_HEADER: &str = "x-frametrace-token";
/// Number of random bytes in a token.
const TOKEN_BYTES: usize = 16;
/// The most bytes of a request's head, which is its first line and its headers.
const MAX_HEAD: usize = 16 * 1024;
/// The most bytes of a settings file the server accepts. A real one is a few hundred.
const MAX_BODY: usize = 64 * 1024;
/// How long a connection may take to send its request. Browsers open connections they never use.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the server keeps running after the last request. A page that is open asks for
/// nothing while it is idle, so this is how long a forgotten server lingers.
const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);
/// How often the server checks for a connection and for having been idle too long.
const ACCEPT_PERIOD: Duration = Duration::from_millis(100);

/// Names the program that opens the settings page, in place of the system's default browser.
const BROWSER_VARIABLE: &str = "FRAMETRACE_BROWSER";

const USAGE: &str = "\
Usage: frametrace <command>

Commands:
  settings [--no-browser]   Open the settings page, starting its server if none is running
  toggle                    Hide the HUD in running games, or show it again
  path                      Print where the settings file is expected
";

/// The option of `settings` that leaves opening the page to the user, for use over SSH.
const NO_BROWSER: &str = "--no-browser";

fn main() -> ExitCode {
    let command = env::args().nth(1);
    let result = match command.as_deref() {
        Some("settings") => serve(env::args().nth(2).as_deref() != Some(NO_BROWSER)),
        Some("toggle") => toggle(),
        Some("path") => settings_file().map(|file| println!("{}", file.display())),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("frametrace: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Returns where the settings file is expected.
fn settings_file() -> io::Result<PathBuf> {
    paths::settings_file()
        .ok_or_else(|| io::Error::other("neither HOME nor XDG_CONFIG_HOME is set"))
}

/// Hides the HUD if it is shown and shows it if it is hidden, in every running game.
///
/// The switch is a marker file that the layer looks for a few times a second. A hotkey that runs
/// this command therefore works in any game, without the layer having to read the keyboard.
fn toggle() -> io::Result<()> {
    let marker = paths::hidden_marker()
        .ok_or_else(|| io::Error::other("neither HOME nor XDG_CONFIG_HOME is set"))?;

    if marker.exists() {
        fs::remove_file(&marker)?;
        println!("The HUD is shown.");
    } else {
        if let Some(directory) = marker.parent() {
            fs::create_dir_all(directory)?;
        }
        fs::write(&marker, "")?;
        println!("The HUD is hidden.");
    }
    Ok(())
}

/// Returns the file a running server leaves its address in, for the next `frametrace settings`.
///
/// It lives in the user's runtime directory, which only the user can read and which is emptied
/// at logout. Without that directory, every call starts a server of its own.
fn address_file() -> Option<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR").filter(|directory| !directory.is_empty())?;
    Some(PathBuf::from(runtime).join("frametrace-settings"))
}

/// Returns the address of a settings server that is already running and answers, if there is one.
fn running_server() -> Option<String> {
    let address = fs::read_to_string(address_file()?).ok()?;
    let (host, token) = address.trim().strip_prefix("http://")?.split_once("/#")?;

    let mut stream = TcpStream::connect(host).ok()?;
    stream.set_read_timeout(Some(READ_TIMEOUT)).ok()?;
    write!(
        stream,
        "GET /api/path HTTP/1.1\r\nHost: {host}\r\n{TOKEN_HEADER}: {token}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;

    answer
        .starts_with("HTTP/1.1 200")
        .then(|| address.trim().to_owned())
}

/// Opens the settings page, served by a server that is already running or by a new one.
///
/// A new server runs until it has been idle for [`IDLE_LIMIT`] or the process is interrupted.
fn serve(open_browser: bool) -> io::Result<()> {
    if let Some(address) = running_server() {
        println!("Settings page: {address}");
        if open_browser {
            open_in_browser(&address);
        }
        return Ok(());
    }

    let file = settings_file()?;
    let token = new_token()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    // The token sits after the `#`, which a browser does not send to any server or log.
    let address = format!("http://127.0.0.1:{port}/#{token}");

    if let Some(address_file) = address_file() {
        // Not being able to leave the address only costs the next call a server of its own.
        let _ = write_private(&address_file, &address);
    }
    println!("Settings file: {}", file.display());
    println!("Settings page: {address}");
    println!("Press Ctrl+C to stop. The server stops by itself after half an hour without use.");
    if open_browser {
        open_in_browser(&address);
    }

    let server = Server {
        file: &file,
        token: &token,
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    };
    let mut last_request = Instant::now();
    while last_request.elapsed() < IDLE_LIMIT {
        match listener.accept() {
            Ok((stream, _)) => {
                last_request = Instant::now();
                // One bad connection must not end the server, and there is nobody to report it
                // to. Some systems hand the listener's non-blocking mode on to the connection.
                let _ = stream
                    .set_nonblocking(false)
                    .and_then(|()| server.handle(stream));
            }
            Err(_) => thread::sleep(ACCEPT_PERIOD),
        }
    }

    if let Some(address_file) = address_file() {
        let _ = fs::remove_file(address_file);
    }
    Ok(())
}

/// Writes `text` to `path` in a file only the user can read. The address holds the token.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    /// Read and write for the owner, nothing for anyone else.
    const OWNER_ONLY: u32 = 0o600;

    // Removing first makes sure the mode below applies, which it only does to a new file.
    let _ = fs::remove_file(path);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(OWNER_ONLY)
        .open(path)?
        .write_all(text.as_bytes())
}

/// Returns a token nobody can guess: random bytes from the kernel, as hexadecimal digits.
fn new_token() -> io::Result<String> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Opens `address` in the user's browser, or in the program [`BROWSER_VARIABLE`] names. If that
/// fails, the address is printed already.
fn open_in_browser(address: &str) {
    let default = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let opener = env::var_os(BROWSER_VARIABLE).unwrap_or_else(|| default.into());
    let _ = Command::new(opener).arg(address).spawn();
}

/// One parsed request.
struct Request {
    method: String,
    path: String,
    host: Option<String>,
    token: Option<String>,
    body: Vec<u8>,
}

/// What the server needs to answer a request.
struct Server<'a> {
    file: &'a Path,
    token: &'a str,
    /// The values of the `Host` header that name this server.
    hosts: [String; 2],
}

impl Server<'_> {
    /// Reads one request from `stream` and answers it.
    fn handle(&self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(READ_TIMEOUT))?;
        let (status, content_type, body) = match read_request(&mut stream) {
            Ok(request) => self.respond(&request),
            Err(_) => ("400 Bad Request", "text/plain", "bad request".into()),
        };

        // The page needs nothing from other sites, and nothing may frame it.
        write!(
            stream,
            "HTTP/1.1 {status}\r\n\
             Content-Type: {content_type}; charset=utf-8\r\n\
             Content-Length: {}\r\n\
             Content-Security-Policy: default-src 'self' 'unsafe-inline'; frame-ancestors 'none'\r\n\
             Cache-Control: no-store\r\n\
             Connection: close\r\n\r\n",
            body.len()
        )?;
        stream.write_all(body.as_bytes())
    }

    /// Returns the status, the content type and the body that answer `request`.
    fn respond(&self, request: &Request) -> (&'static str, &'static str, String) {
        let named_here = request
            .host
            .as_ref()
            .is_some_and(|host| self.hosts.contains(host));
        if !named_here {
            return ("403 Forbidden", "text/plain", "unknown host".into());
        }
        if (request.method.as_str(), request.path.as_str()) == ("GET", "/") {
            return ("200 OK", "text/html", PAGE.into());
        }

        // Everything else is the API, which only the page this server handed its token to may use.
        if request.token.as_deref() != Some(self.token) {
            return (
                "403 Forbidden",
                "text/plain",
                "missing or wrong token".into(),
            );
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/api/path") => ("200 OK", "text/plain", abbreviate(self.file)),
            // A file that does not exist yet reads as an empty one.
            ("GET", "/api/settings") => (
                "200 OK",
                "text/plain",
                fs::read_to_string(self.file).unwrap_or_default(),
            ),
            ("PUT", "/api/settings") => match self.save(&request.body) {
                Ok(()) => ("200 OK", "text/plain", "saved".into()),
                Err(error) => ("500 Internal Server Error", "text/plain", error.to_string()),
            },
            _ => ("404 Not Found", "text/plain", "not found".into()),
        }
    }

    /// Replaces the settings file with `text`.
    ///
    /// The text is written next to the file and moved over it, so a game that reads the file at
    /// that moment sees the old settings or the new ones, never half of each.
    fn save(&self, text: &[u8]) -> io::Result<()> {
        if core::str::from_utf8(text).is_err() {
            return Err(io::Error::other("the settings are not text"));
        }
        if let Some(directory) = self.file.parent() {
            fs::create_dir_all(directory)?;
        }

        let staged = self.file.with_extension("toml.new");
        fs::write(&staged, text)?;
        fs::rename(&staged, self.file)
    }
}

/// Returns `path` for display, with the home directory written as `~`.
fn abbreviate(path: &Path) -> String {
    let in_home = env::var_os("HOME").and_then(|home| path.strip_prefix(home).ok());

    match in_home {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Reads and parses one HTTP request.
fn read_request(stream: &mut TcpStream) -> io::Result<Request> {
    let malformed = || io::Error::other("malformed request");

    // Read until the blank line that ends the head. A body may already follow it.
    let mut received = Vec::new();
    let mut chunk = [0_u8; 2048];
    let head_end = loop {
        if let Some(end) = received.windows(4).position(|window| window == b"\r\n\r\n") {
            break end;
        }
        let count = stream.read(&mut chunk)?;
        if count == 0 || received.len() + count > MAX_HEAD + MAX_BODY {
            return Err(malformed());
        }
        received.extend_from_slice(chunk.get(..count).ok_or_else(malformed)?);
    };
    if head_end > MAX_HEAD {
        return Err(malformed());
    }

    let head = core::str::from_utf8(received.get(..head_end).ok_or_else(malformed)?)
        .map_err(|_| malformed())?;
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().ok_or_else(malformed)?.split(' ');
    let method = request_line.next().ok_or_else(malformed)?.to_owned();
    let path = request_line.next().ok_or_else(malformed)?.to_owned();

    let (mut host, mut token, mut length) = (None, None, 0_usize);
    for line in lines {
        let (name, value) = line.split_once(':').ok_or_else(malformed)?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "host" => host = Some(value.to_owned()),
            TOKEN_HEADER => token = Some(value.to_owned()),
            "content-length" => length = value.parse().map_err(|_| malformed())?,
            _ => {}
        }
    }
    if length > MAX_BODY {
        return Err(malformed());
    }

    // Part of the body may have arrived with the head. The rest is read now.
    let mut body = received.split_off(head_end + 4);
    body.truncate(length);
    let already_read = body.len();
    body.resize(length, 0);
    stream.read_exact(body.get_mut(already_read..).ok_or_else(malformed)?)?;

    Ok(Request {
        method,
        path,
        host,
        token,
        body,
    })
}
