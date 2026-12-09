//! SSH tunnels for server connections: the system's `ssh` forwards a free local port to the database's host and port
//! through a bastion, signing in with the user's keys or agent only (`BatchMode`: never a password prompt, so no
//! secret passes through Lenz SQL). The connection then reaches `127.0.0.1` at that port while TLS still checks the
//! database's own host name. The tunnel lives as long as the connection's task holds it; dropping it ends `ssh`.
use std::{
    io::Read,
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// A bastion to reach a server through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ssh {
    pub host: String,
    pub port: u16,
    /// Empty: ssh's own default (its config, else the local user).
    pub user: String,
    /// A private key file; none: ssh's config and agent decide.
    pub key: Option<PathBuf>,
}

/// How long the tunnel may take to accept a connection.
const READY: Duration = Duration::from_secs(20);

/// A running tunnel.
pub struct Tunnel {
    child: Child,
    pub port: u16,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `ssh`'s arguments forwarding local `port` to `host`:`target` through `ssh`.
pub fn args(ssh: &Ssh, port: u16, host: &str, target: u16) -> Vec<String> {
    let mut args = vec!["-N".to_owned(), "-T".to_owned(), "-o".into(), "BatchMode=yes".into(), "-o".into(), "ExitOnForwardFailure=yes".into(),
        "-o".into(), "ServerAliveInterval=30".into(), "-o".into(), "ConnectTimeout=15".into(),
        "-L".into(), format!("127.0.0.1:{port}:{host}:{target}"), "-p".into(), ssh.port.to_string()];
    if let Some(key) = &ssh.key { args.extend(["-i".to_owned(), key.display().to_string(), "-o".into(), "IdentitiesOnly=yes".into()]); }
    // `--` ends ssh's options: a host or user written as `-oProxyCommand=…` stays a destination, never an option.
    args.push("--".into());
    args.push(if ssh.user.trim().is_empty() { ssh.host.clone() } else { format!("{}@{}", ssh.user.trim(), ssh.host) });
    args
}

/// Starts `ssh` forwarding a free local port to `host`:`target`, and waits until the port accepts connections; or
/// why it did not.
pub fn open(ssh: &Ssh, host: &str, target: u16) -> Result<Tunnel, String> {
    open_with(Path::new("ssh"), ssh, host, target)
}

fn open_with(program: &Path, ssh: &Ssh, host: &str, target: u16) -> Result<Tunnel, String> {
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|l| l.local_addr()).map_err(|e| format!("SSH tunnel: no free local port: {e}"))?.port();
    let child = Command::new(program).args(args(ssh, port, host, target)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()
        .map_err(|e| format!("SSH tunnel: cannot start ssh: {e} (install OpenSSH's client)"))?;
    let mut tunnel = Tunnel { child, port };
    let deadline = Instant::now() + READY;
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    loop {
        if let Ok(Some(status)) = tunnel.child.try_wait() {
            let mut why = String::new();
            if let Some(mut err) = tunnel.child.stderr.take() { let _ = err.read_to_string(&mut why); }
            let why = why.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("").trim().to_owned();
            return Err(format!("SSH tunnel to {} ended ({status}){}", ssh.host, if why.is_empty() { String::new() } else { format!(": {why}") }));
        }
        if TcpStream::connect_timeout(&at, Duration::from_millis(200)).is_ok() { return Ok(tunnel); }
        if Instant::now() > deadline { return Err(format!("SSH tunnel to {} did not open in {} s", ssh.host, READY.as_secs())); }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_forwards_a_local_port_with_keys_only() {
        let ssh = Ssh { host: "bastion".into(), port: 2222, user: "me".into(), key: Some("/k/id".into()) };
        assert_eq!(args(&ssh, 40000, "db.internal", 5432).join(" "),
            "-N -T -o BatchMode=yes -o ExitOnForwardFailure=yes -o ServerAliveInterval=30 -o ConnectTimeout=15 -L 127.0.0.1:40000:db.internal:5432 -p 2222 -i /k/id -o IdentitiesOnly=yes -- me@bastion");
        let plain = Ssh { user: String::new(), key: None, ..ssh };
        assert!(args(&plain, 1, "h", 2).last().is_some_and(|a| a == "bastion"));
    }

    #[test]
    fn a_host_or_user_like_an_option_stays_the_destination() {
        let ssh = Ssh { host: "-oProxyCommand=touch x".into(), port: 22, user: String::new(), key: None };
        let a = args(&ssh, 1, "h", 2);
        assert_eq!(a[a.len() - 2..], ["--", "-oProxyCommand=touch x"]);
        let ssh = Ssh { user: "-oProxyCommand=touch x".into(), host: "b".into(), ..ssh };
        assert_eq!(args(&ssh, 1, "h", 2)[a.len() - 2..], ["--", "-oProxyCommand=touch x@b"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_tunnel_that_ends_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("ssh");
        std::fs::write(&fake, "#!/bin/sh\necho 'Permission denied (publickey).' >&2\nexit 255\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ssh = Ssh { host: "bastion".into(), port: 22, user: String::new(), key: None };
        let e = open_with(&fake, &ssh, "db", 5432).err().unwrap();
        assert!(e.contains("Permission denied (publickey)") && e.starts_with("SSH tunnel to bastion ended"), "{e}");
    }
}
