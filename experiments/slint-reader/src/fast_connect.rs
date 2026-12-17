//! Download clients that connect as quickly over IPv4 as over IPv6.
//!
//! ureq tries a host's addresses one after another, giving the first (usually
//! IPv6) about half of the connect budget. On networks where IPv6 to a host is
//! slow but not refused, every download then waits several seconds before it
//! falls back to IPv4: a recitation provider took 11 s per connection this way
//! on a tester's Mac, against 8 ms over IPv4. Browsers avoid this by trying
//! both families side by side (Happy Eyeballs, RFC 8305), and so does this.
//!
//! The lookup here races one IPv6 and one IPv4 connection, IPv6 first with the
//! standard 250 ms head start, and puts the family that connected first at the
//! front of the list ureq then tries. The answer is kept for each host for a
//! few minutes, so only a host's first request waits for the race. The probe
//! connections send nothing and are closed at once.
use std::{
    collections::HashMap,
    net::{SocketAddr, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use ureq::{
    config::Config,
    http::Uri,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};

/// RFC 8305's recommended head start for IPv6.
const IPV6_HEAD_START: Duration = Duration::from_millis(250);
/// How long a probe connection may take before it counts as lost.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a host's winning family is remembered.
const REMEMBER: Duration = Duration::from_secs(10 * 60);

/// An agent with `config` whose connections race IPv6 against IPv4.
pub fn agent(config: Config) -> ureq::Agent {
    ureq::Agent::with_parts(
        config,
        DefaultConnector::default(),
        RacingResolver::default(),
    )
}

#[derive(Default)]
struct RacingResolver {
    inner: DefaultResolver,
    /// Host and port, to whether IPv4 won and when.
    winners: Mutex<HashMap<String, (bool, Instant)>>,
}

impl std::fmt::Debug for RacingResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RacingResolver")
    }
}

impl Resolver for RacingResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut addresses = self.inner.resolve(uri, config, timeout)?;
        let first_v6 = addresses.iter().find(|a| a.is_ipv6()).copied();
        let first_v4 = addresses.iter().find(|a| a.is_ipv4()).copied();
        let (Some(v6), Some(v4)) = (first_v6, first_v4) else {
            return Ok(addresses);
        };
        let key = format!("{}:{}", uri.host().unwrap_or_default(), v4.port());
        let remembered = self
            .winners
            .lock()
            .ok()
            .and_then(|w| w.get(&key).copied())
            .filter(|(_, at)| at.elapsed() < REMEMBER)
            .map(|(v4_won, _)| v4_won);
        let v4_first = match remembered {
            Some(v4_won) => v4_won,
            None => {
                let Some(v4_won) = race(v6, v4) else {
                    // Neither connected quickly: keep the system's order.
                    return Ok(addresses);
                };
                if let Ok(mut winners) = self.winners.lock() {
                    winners.insert(key, (v4_won, Instant::now()));
                }
                v4_won
            }
        };
        // A stable sort keeps the system's order within each family.
        addresses.sort_by_key(|a| a.is_ipv4() != v4_first);
        Ok(addresses)
    }
}

/// Connects to both addresses, IPv6 first, and says whether IPv4 won.
/// None when neither connected within the probe timeout.
fn race(v6: SocketAddr, v4: SocketAddr) -> Option<bool> {
    let (sender, receiver) = mpsc::channel();
    let won = Arc::new(AtomicBool::new(false));
    for (address, delay) in [(v6, Duration::ZERO), (v4, IPV6_HEAD_START)] {
        let (sender, won) = (sender.clone(), won.clone());
        thread::spawn(move || {
            thread::sleep(delay);
            // IPv6 answered within its head start: no second connection.
            if won.load(Ordering::Acquire) {
                return;
            }
            // Losing threads finish within the probe timeout; their result is
            // dropped with the closed channel.
            if TcpStream::connect_timeout(&address, PROBE_TIMEOUT).is_ok() {
                won.store(true, Ordering::Release);
                let _ = sender.send(address.is_ipv4());
            }
        });
    }
    drop(sender);
    receiver.recv_timeout(IPV6_HEAD_START + PROBE_TIMEOUT).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn the_family_that_answers_wins() {
        // Only IPv4 listens, so the IPv6 probe is refused and IPv4 wins.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let v4: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let v6: SocketAddr = format!("[::1]:{port}").parse().unwrap();
        // If something else listens on ::1 at that port, IPv6 may win: allowed.
        assert!(race(v6, v4).is_some());
        drop(listener);
    }

    #[test]
    fn nothing_listening_keeps_the_system_order() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let v4: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let v6: SocketAddr = format!("[::1]:{port}").parse().unwrap();
        assert_eq!(race(v6, v4), None);
    }
}
