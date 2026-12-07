//! 綁哪些介面：只綁私有網段（192.168.25.x 的 VPN 排第一）與明確指定的位址，絕不綁 0.0.0.0／`::`。

use std::net::IpAddr;

#[derive(Debug, PartialEq, Eq)]
pub struct BindError(pub String);

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BindError {}

/// 使用者用 `--bind` 指定的位址：萬用位址一律拒絕。
pub fn check_explicit(ip: IpAddr) -> Result<IpAddr, BindError> {
    if ip.is_unspecified() {
        Err(BindError(format!(
            "{ip} 會綁到每一張網卡（含對外的），只接受單一位址，例如 192.168.25.4 或 127.0.0.1"
        )))
    } else {
        Ok(ip)
    }
}

/// 沒指定 `--bind` 時從本機的位址裡挑：私有網段的 IPv4，`192.168.25.` 開頭的排最前面。
pub fn choose_lan(candidates: &[IpAddr]) -> Vec<IpAddr> {
    let mut out: Vec<IpAddr> = candidates
        .iter()
        .copied()
        .filter(|ip| match ip {
            IpAddr::V4(v4) => v4.is_private(),
            IpAddr::V6(_) => false,
        })
        .collect();
    out.sort_by_key(|ip| (!is_vpn(ip), *ip));
    out.dedup();
    out
}

fn is_vpn(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.octets()[..3] == [192, 168, 25])
}

pub fn local_lan_addrs() -> std::io::Result<Vec<IpAddr>> {
    let all: Vec<IpAddr> = if_addrs::get_if_addrs()?
        .into_iter()
        .map(|i| i.ip())
        .collect();
    Ok(choose_lan(&all))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn default_binding_keeps_private_v4_with_the_vpn_first() {
        let got = choose_lan(&[
            ip("0.0.0.0"),
            ip("127.0.0.1"),
            ip("192.168.31.20"),
            ip("8.8.8.8"),
            ip("169.254.10.1"),
            ip("192.168.25.4"),
            ip("fe80::1"),
            ip("10.0.0.5"),
            ip("192.168.31.20"),
        ]);
        assert_eq!(
            got,
            vec![ip("192.168.25.4"), ip("10.0.0.5"), ip("192.168.31.20")]
        );
    }

    #[test]
    fn explicit_wildcards_are_refused() {
        assert!(check_explicit(ip("0.0.0.0")).is_err());
        assert!(check_explicit(ip("::")).is_err());
        assert_eq!(check_explicit(ip("127.0.0.1")), Ok(ip("127.0.0.1")));
    }
}
