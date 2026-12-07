//! `/pair` 的來源 IP 速率限制。PIN 自己的「錯 5 次作廢」只管一組 PIN；
//! 攻擊者可以等使用者每次產生新 PIN 時再各猜 5 次，這裡把同一個 IP 的猜錯次數跨 PIN 累計起來。

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// 同一個 IP 在 [`PAIR_IP_WINDOW`] 內猜錯這麼多次，就暫時不收它的 `/pair`（429）。
pub const PAIR_IP_MAX_FAILURES: usize = 10;
pub const PAIR_IP_WINDOW: Duration = Duration::from_secs(10 * 60);
/// 記著的 IP 超過這麼多個時，順手清掉已經沒有失敗紀錄的。
const TRACKED_MAX: usize = 1024;

#[derive(Debug, Default)]
pub struct PairThrottle {
    failures: HashMap<IpAddr, VecDeque<Instant>>,
}

impl PairThrottle {
    /// 這個 IP 現在不能試的話，回還要等多久。
    pub fn wait(&mut self, ip: IpAddr, now: Instant) -> Option<Duration> {
        let q = self.failures.get_mut(&ip)?;
        forget_old(q, now);
        if q.len() < PAIR_IP_MAX_FAILURES {
            return None;
        }
        let oldest = *q.front().expect("剛確認過有 PAIR_IP_MAX_FAILURES 筆");
        Some(PAIR_IP_WINDOW.saturating_sub(now.duration_since(oldest)))
    }

    /// 猜錯一次（錯的 PIN、不認得的 `pair_token`）。
    pub fn failed(&mut self, ip: IpAddr, now: Instant) {
        if self.failures.len() >= TRACKED_MAX {
            self.failures.retain(|_, q| {
                forget_old(q, now);
                !q.is_empty()
            });
        }
        let q = self.failures.entry(ip).or_default();
        forget_old(q, now);
        q.push_back(now);
        while q.len() > PAIR_IP_MAX_FAILURES {
            q.pop_front();
        }
    }

    /// 配對成功：這個 IP 之前猜錯的不再算。
    pub fn succeeded(&mut self, ip: IpAddr) {
        self.failures.remove(&ip);
    }
}

fn forget_old(q: &mut VecDeque<Instant>, now: Instant) {
    while q
        .front()
        .is_some_and(|t| now.duration_since(*t) >= PAIR_IP_WINDOW)
    {
        q.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn too_many_failures_block_that_ip_until_the_oldest_one_ages_out() {
        let mut t = PairThrottle::default();
        let start = Instant::now();
        let a = ip("192.168.25.7");
        for i in 0..PAIR_IP_MAX_FAILURES - 1 {
            t.failed(a, start + Duration::from_secs(i as u64));
            assert_eq!(t.wait(a, start + Duration::from_secs(i as u64)), None);
        }
        let last = start + Duration::from_secs(PAIR_IP_MAX_FAILURES as u64);
        t.failed(a, last);
        assert_eq!(
            t.wait(a, last),
            Some(PAIR_IP_WINDOW - Duration::from_secs(PAIR_IP_MAX_FAILURES as u64)),
            "等到第一次失敗滿 10 分鐘"
        );
        assert_eq!(t.wait(ip("192.168.25.8"), last), None, "別的 IP 不受影響");
        assert_eq!(
            t.wait(a, start + PAIR_IP_WINDOW),
            None,
            "最早那次過了視窗，剩 9 次，可以再試"
        );
    }

    #[test]
    fn failures_spread_wider_than_the_window_never_block() {
        let mut t = PairThrottle::default();
        let start = Instant::now();
        let a = ip("10.0.0.5");
        let gap = PAIR_IP_WINDOW / (PAIR_IP_MAX_FAILURES as u32 - 1) + Duration::from_secs(1);
        for i in 0..3 * PAIR_IP_MAX_FAILURES as u32 {
            let at = start + gap * i;
            t.failed(a, at);
            assert_eq!(t.wait(a, at), None, "第 {i} 次");
        }
    }

    #[test]
    fn a_successful_pairing_clears_that_ips_failures() {
        let mut t = PairThrottle::default();
        let now = Instant::now();
        let a = ip("192.168.25.7");
        for _ in 0..PAIR_IP_MAX_FAILURES {
            t.failed(a, now);
        }
        assert!(t.wait(a, now).is_some());
        t.succeeded(a);
        assert_eq!(t.wait(a, now), None);
    }
}
