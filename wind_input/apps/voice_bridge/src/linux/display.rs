use super::process::{Process, quiet};
use anyhow::{Result, ensure};
use std::fs::File;
use std::io::Write;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::{xproto::*, xtest::ConnectionExt as _};
use x11rb::rust_connection::{DefaultStream, RustConnection};

pub(super) struct Desktop {
    pub server: Process,
    directory: tempfile::TempDir,
    name: String,
    connection: RustConnection,
}

impl Desktop {
    pub fn start() -> Result<Self> {
        let directory = tempfile::tempdir_in("/tmp")?;
        let authority = directory.path().join("authority");
        File::create_new(&authority)?;
        let mut random = [0u8; 18];
        getrandom::getrandom(&mut random).map_err(|_| anyhow::anyhow!("No randomness"))?;
        let number = 1000 + u16::from_ne_bytes([random[0], random[1]]) % 20000;
        let name = format!(":{number}");
        let cookie = &random[2..];
        let mut auth = Process::spawn(
            quiet("xauth")
                .arg("-f")
                .arg(&authority)
                .args(["source", "-"])
                .stdin(Stdio::piped()),
        )?;
        {
            let mut input = auth.0.stdin.take().expect("piped xauth");
            write!(input, "add {name} . ")?;
            for byte in cookie {
                write!(input, "{byte:02x}")?;
            }
            writeln!(input)?;
        }
        ensure!(
            auth.wait(Instant::now() + Duration::from_secs(3))?
                .success(),
            "Xauth failed"
        );

        // 只连接本次 Xvfb 确认就绪的本地显示器，不回退到用户桌面。
        let mut server = Process::piped(
            quiet("Xvfb")
                .args([&name, "-displayfd", "1", "-auth"])
                .arg(&authority)
                .args(["-nolisten", "tcp", "-screen", "0", "1280x800x24"]),
        )?;
        let ready = server.read(Instant::now() + Duration::from_secs(5), 64, true, false)?;
        ensure!(
            ready == format!("{number}\n").as_bytes(),
            "Private display unavailable"
        );
        server.alive()?;
        // WSL 的 X11 目录可能只读，Xvfb 仍可在 Linux 抽象套接字上监听。
        let path = format!("/tmp/.X11-unix/X{number}");
        let addr = SocketAddr::from_abstract_name(path.as_bytes())?;
        let socket = UnixStream::connect_addr(&addr).or_else(|_| UnixStream::connect(path))?;
        let (stream, _) = DefaultStream::from_unix_stream(socket)?;
        let connection = RustConnection::connect_to_stream_with_auth_info(
            stream,
            0,
            b"MIT-MAGIC-COOKIE-1".to_vec(),
            cookie.to_vec(),
        )?;
        connection.xtest_get_version(2, 2)?.reply()?;
        Ok(Self {
            server,
            directory,
            name,
            connection,
        })
    }

    pub fn command(&self, executable: &std::path::Path) -> Command {
        let mut cmd = quiet(executable);
        cmd.env("DISPLAY", &self.name)
            .env("WIND_VOICE_XVFB", &self.name)
            .env("XAUTHORITY", self.directory.path().join("authority"));
        cmd
    }

    pub fn focus(&self) -> Result<()> {
        let conn = &self.connection;
        let root = conn.setup().roots[0].root;
        conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, root, 140, 160, 0)?
            .check()?;
        for event in [BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT] {
            conn.xtest_fake_input(event, 1, 0, root, 0, 0, 0)?.check()?;
        }
        Ok(())
    }

    pub fn right_alt(&self) -> Result<u8> {
        let info = self.connection.setup();
        let keys = self
            .connection
            .get_keyboard_mapping(info.min_keycode, info.max_keycode - info.min_keycode + 1)?
            .reply()?;
        ensure!(keys.keysyms_per_keycode > 0, "No keyboard map");
        // XK_Alt_R 只取主键位，避免隐式按下左 Alt 或 AltGr。
        let index = keys
            .keysyms
            .chunks(keys.keysyms_per_keycode.into())
            .position(|row| row[0] == 0xffea)
            .ok_or_else(|| anyhow::anyhow!("No right Alt"))?;
        Ok(info.min_keycode + index as u8)
    }

    pub fn key(&self, code: u8, down: bool) -> Result<()> {
        let event = if down {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        self.connection
            .xtest_fake_input(event, code, 0, 0, 0, 0, 0)?
            .check()?;
        Ok(())
    }
}
