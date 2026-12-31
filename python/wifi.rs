use idevice::{
    pairing_file::PairingFile, provider::IdeviceProvider, usbmuxd::UsbmuxdAddr, Idevice,
    IdeviceError,
};
use rootcause::prelude::*;
use std::{future::Future, net::IpAddr, pin::Pin};
use tokio::net::TcpStream;

#[derive(Debug)]
pub struct Wifi {
    addr: IpAddr,
    pair: PairingFile,
}
impl Wifi {
    pub async fn paired(udid: &str, host: &str) -> Result<Self, Report> {
        let addr = tokio::net::lookup_host((host, 62078))
            .await?
            .find(|s| matches!(s.ip(),IpAddr::V4(i) if i.is_private()||i.is_link_local()))
            .ok_or_else(|| report!("local IPv4 required"))?
            .ip();
        let pair = UsbmuxdAddr::default()
            .connect(2)
            .await?
            .get_pair_record(udid)
            .await?;
        Ok(Self { addr, pair })
    }
}
impl IdeviceProvider for Wifi {
    fn connect(
        &self,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Idevice, IdeviceError>> + Send>> {
        let addr = self.addr;
        Box::pin(async move {
            let stream = TcpStream::connect((addr, port)).await?;
            stream.set_nodelay(true)?;
            Ok(Idevice::new(Box::new(stream), "ReSignKit-WiFi"))
        })
    }
    fn label(&self) -> &str {
        "ReSignKit-WiFi"
    }
    fn get_pairing_file(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<PairingFile, IdeviceError>> + Send>> {
        let file = self.pair.clone();
        Box::pin(async move { Ok(file) })
    }
}

// Finder may retain the pairing record without listing the device in usbmuxd.
async fn bonjour(args: &[&str]) -> String {
    use std::process::Stdio;
    let Ok(mut process) = tokio::process::Command::new("/usr/bin/dns-sd")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    else {
        return String::new();
    };
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let _ = process.start_kill();
    process
        .wait_with_output()
        .await
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}
pub async fn hosts() -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    for line in bonjour(&["-B", "_apple-mobdev2._tcp", "local."])
        .await
        .lines()
    {
        if !line.contains(" Add ") {
            continue;
        }
        if let Some(name) = line.split_whitespace().last() {
            if name.contains('@') && name.len() < 128 && !name.starts_with('-') {
                names.insert(name.to_string());
            }
        }
    }
    let mut hosts = std::collections::BTreeSet::new();
    for name in names.into_iter().take(8) {
        for line in bonjour(&["-L", &name, "_apple-mobdev2._tcp", "local."])
            .await
            .lines()
        {
            if let Some((_, tail)) = line.split_once("can be reached at ") {
                if let Some((host, _)) = tail.split_once(':') {
                    if host.ends_with(".local.")
                        && host
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
                    {
                        hosts.insert(host.to_owned());
                    }
                }
            }
        }
    }
    hosts.into_iter().collect()
}
pub async fn verified(udid: &str, host: &str) -> Result<(Wifi, String), Report> {
    let d = Wifi::paired(udid, host).await?;
    let info = tokio::time::timeout(
        std::time::Duration::from_secs(12),
        isideload::util::device::IdeviceInfo::from_device(&d),
    )
    .await??;
    if info.udid != udid {
        bail!("device mismatch")
    }
    Ok((d, info.name))
}

// Keep a single heartbeat alive until the last device service has closed.
pub struct Heartbeat(tokio::task::JoinHandle<()>);
impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.0.abort()
    }
}
pub async fn heartbeat(d: &impl IdeviceProvider) -> Result<Heartbeat, Report> {
    use idevice::{heartbeat::HeartbeatClient, IdeviceService};
    let mut stream = HeartbeatClient::connect(d).await?;
    let task = tokio::spawn(async move {
        let mut wait = 30;
        while let Ok(interval) = stream.get_marco(wait).await {
            if stream.send_polo().await.is_err() {
                break;
            }
            wait = interval.saturating_add(10);
        }
    });
    Ok(Heartbeat(task))
}

#[derive(Debug)]
pub enum Route {
    Mux(idevice::provider::UsbmuxdProvider),
    Direct(Wifi),
}
impl Route {
    fn inner(&self) -> &dyn IdeviceProvider {
        match self {
            Self::Mux(p) => p,
            Self::Direct(p) => p,
        }
    }
    pub fn host(&self) -> Option<String> {
        match self {
            Self::Direct(p) => Some(p.addr.to_string()),
            _ => None,
        }
    }
}
impl IdeviceProvider for Route {
    fn connect(
        &self,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Idevice, IdeviceError>> + Send>> {
        self.inner().connect(port)
    }
    fn label(&self) -> &str {
        self.inner().label()
    }
    fn get_pairing_file(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<PairingFile, IdeviceError>> + Send>> {
        self.inner().get_pairing_file()
    }
}
pub fn local(host: &str) -> bool {
    host.parse::<IpAddr>()
        .is_ok_and(|ip| matches!(ip,IpAddr::V4(i) if i.is_private()||i.is_link_local()))
        || (host.len() < 256
            && (host.ends_with(".local.") || host.ends_with(".local"))
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c)))
}
