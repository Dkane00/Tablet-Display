//! "Web page" mode: the tablet shows a web page, with nothing captured from a
//! screen. For machines with no desktop, such as a Raspberry Pi dashboard.
//!
//! An address on this machine (localhost or its own name) is carried over the
//! USB cable with `adb reverse`. Any other address is opened by the tablet over
//! its own network.

use crate::config::Config;
use crate::{adb, log, session};
use std::io::Read;
use std::net::TcpStream;

/// What the tablet should load for an address, and the USB tunnel it needs.
#[derive(Debug, PartialEq)]
pub struct Target {
    /// The address as the user knows it.
    pub address: String,
    /// The address the tablet loads.
    pub load: String,
    /// (port on the tablet, port on this machine), for addresses on this machine.
    pub tunnel: Option<(u16, u16)>,
}

/// Apps may not listen below 1024, so low ports get another number on the tablet.
pub fn tablet_port(port: u16) -> u16 {
    if port < 1024 {
        27000 + port
    } else {
        port
    }
}

pub fn resolve(address: &str, own_name: &str) -> Result<Target, String> {
    let address = address.trim();
    let full = if address.contains("://") { address.to_string() } else { format!("http://{address}") };
    let (scheme, rest) = full.split_once("://").ok_or("not a web address")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!("only http and https addresses work (got {scheme})"));
    }
    let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(cut);
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = match host_port.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']').ok_or("missing ] in the address")?;
            (host, after.strip_prefix(':'))
        }
        None => match host_port.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        },
    };
    if host.is_empty() {
        return Err("the address has no host name".into());
    }
    let port = match port {
        Some(p) => p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| format!("bad port {p}"))?,
        None if scheme == "https" => 443,
        None => 80,
    };
    let host = host.to_ascii_lowercase();
    let own = own_name.to_ascii_lowercase();
    let here = ["localhost", "127.0.0.1", "::1"].contains(&host.as_str())
        || (!own.is_empty() && (host == own || host == format!("{own}.local")));
    if !here {
        return Ok(Target { address: full.clone(), load: full, tunnel: None });
    }
    let on_tablet = tablet_port(port);
    let load = format!("{scheme}://127.0.0.1:{on_tablet}{path}");
    Ok(Target { address: full.clone(), load, tunnel: Some((on_tablet, port)) })
}

fn host_name() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most the length we give it.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) } == 0;
    let len = buf.iter().position(|&b| b == 0).unwrap_or(0);
    if ok {
        String::from_utf8_lossy(&buf[..len]).to_string()
    } else {
        String::new()
    }
}

/// One tablet connection in web mode: say which page to show, then wait.
pub fn run(pc_cfg: &Config, cfg: &Config, mut stream: TcpStream) -> Result<(), String> {
    let name = host_name();
    let mut note = String::new();
    let target = resolve(&cfg.web_url, &name).or_else(|e| {
        note = format!("{} can't be opened: {e}", cfg.web_url);
        log(&note);
        resolve(&pc_cfg.web_url, &name)
    })?;
    if let Some((tablet, here)) = target.tunnel {
        adb::tunnel(cfg, tablet, here)?;
    }
    // Other ports the page links to, such as a web terminal.
    for &port in &cfg.web_ports {
        if let Err(e) = adb::tunnel(cfg, tablet_port(port), port) {
            log(&format!("port {port}: {e}"));
        }
    }
    let info = format!(
        "mode=web\nweb_load={}\nweb_address={}\npc.web_url={}\nnote={}\n",
        target.load,
        target.address,
        pc_cfg.web_url,
        note.replace('\n', " ")
    );
    let mut buf = Vec::new();
    session::send(&mut stream, &mut buf, session::OUT_INFO, info.as_bytes()).map_err(|e| e.to_string())?;
    log(&format!("tablet connected; showing {}", target.address));

    // Nothing more to do until the tablet leaves.
    let mut chunk = [0u8; 256];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    log("tablet disconnected");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(address: &str) -> (String, Option<(u16, u16)>) {
        let t = resolve(address, "wpsd").unwrap();
        (t.load, t.tunnel)
    }

    #[test]
    fn this_machine_goes_over_usb() {
        assert_eq!(load("http://localhost/"), ("http://127.0.0.1:27080/".into(), Some((27080, 80))));
        assert_eq!(load("wpsd.local/admin/?a=1"), ("http://127.0.0.1:27080/admin/?a=1".into(), Some((27080, 80))));
        assert_eq!(load("https://WPSD"), ("https://127.0.0.1:27443".into(), Some((27443, 443))));
        assert_eq!(load("http://[::1]:8080/x"), ("http://127.0.0.1:8080/x".into(), Some((8080, 8080))));
    }

    #[test]
    fn other_addresses_are_left_alone() {
        assert_eq!(load("192.168.1.20/dash"), ("http://192.168.1.20/dash".into(), None));
        assert_eq!(load("http://localhost.example.com/"), ("http://localhost.example.com/".into(), None));
        assert_eq!(load("http://localhost@example.com/"), ("http://localhost@example.com/".into(), None));
    }

    #[test]
    fn rejects_what_is_not_a_web_address() {
        assert!(resolve("file:///etc/passwd", "wpsd").is_err());
        assert!(resolve("http://", "wpsd").is_err());
        assert!(resolve("localhost:99999", "wpsd").is_err());
    }
}
