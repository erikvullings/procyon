//! WS-Discovery probe for Windows hosts (task 0541).
//!
//! Windows machines that share files answer a `Probe` sent to the WS-Discovery multicast group
//! (239.255.255.250:3702) with a `ProbeMatches` message; [`parse_probe_match`] reads the host
//! out of it. Only the host is learned, so the result is an SMB entry without a port.

use std::{
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    time::{Duration, Instant},
};

use super::discovery::{DiscoveredService, parse_probe_match};

/// The WS-Discovery multicast group and port.
pub(crate) const MULTICAST: SocketAddr =
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 3702));

fn probe_message(message_id: &str) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>",
            "<soap:Envelope xmlns:soap=\"http://www.w3.org/2003/05/soap-envelope\" ",
            "xmlns:wsa=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" ",
            "xmlns:wsd=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\">",
            "<soap:Header>",
            "<wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To>",
            "<wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action>",
            "<wsa:MessageID>urn:uuid:{id}</wsa:MessageID>",
            "</soap:Header>",
            "<soap:Body><wsd:Probe/></soap:Body></soap:Envelope>"
        ),
        id = message_id
    )
}

/// Sends one `Probe` to `target` and collects the hosts that answer within `wait`.
///
/// # Errors
/// An I/O error when the socket cannot be created or the probe cannot be sent.
pub(crate) fn probe(target: SocketAddr, wait: Duration) -> io::Result<Vec<DiscoveredService>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.send_to(
        probe_message(&uuid::Uuid::new_v4().to_string()).as_bytes(),
        target,
    )?;
    let deadline = Instant::now() + wait;
    let mut hosts: Vec<DiscoveredService> = Vec::new();
    let mut buffer = vec![0_u8; 16 * 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(hosts);
        }
        socket.set_read_timeout(Some(left))?;
        match socket.recv_from(&mut buffer) {
            Ok((length, _)) => {
                let xml = String::from_utf8_lossy(&buffer[..length]);
                for service in parse_probe_match(&xml) {
                    if !hosts.iter().any(|known| known.host == service.host) {
                        hosts.push(service);
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(hosts);
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = concat!(
        "<s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" ",
        "xmlns:d=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\"><s:Body>",
        "<d:ProbeMatches><d:ProbeMatch><d:XAddrs>http://192.168.1.50:5357/abc</d:XAddrs>",
        "</d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>"
    );

    /// A responder on loopback stands in for a Windows host: it checks it got a `Probe` and
    /// answers with a `ProbeMatches`, twice, so the probe must also deduplicate.
    #[test]
    fn a_host_that_answers_the_probe_is_listed_once() {
        let responder = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind responder");
        let address = responder.local_addr().expect("address");
        let thread = std::thread::spawn(move || {
            let mut buffer = vec![0_u8; 4096];
            let (length, from) = responder.recv_from(&mut buffer).expect("receive probe");
            let request = String::from_utf8_lossy(&buffer[..length]).into_owned();
            assert!(request.contains("discovery/Probe"), "{request}");
            responder.send_to(ANSWER.as_bytes(), from).expect("answer");
            responder
                .send_to(ANSWER.as_bytes(), from)
                .expect("answer again");
        });

        let found = probe(address, Duration::from_millis(500)).expect("probe");
        thread.join().expect("responder thread");

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].host, "192.168.1.50");
        assert_eq!(found[0].port, None);
    }

    #[test]
    fn silence_is_an_empty_list_not_an_error() {
        let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let found = probe(
            silent.local_addr().expect("address"),
            Duration::from_millis(100),
        )
        .expect("probe");
        assert!(found.is_empty());
    }
}
