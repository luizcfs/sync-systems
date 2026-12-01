use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

/// Constrói um Magic Packet Wake-on-LAN padrão IEEE (6 bytes 0xFF + 16x MAC de 6 bytes = 102 bytes).
pub fn build_magic_packet(mac: &str) -> Result<[u8; 102], String> {
    let cleaned: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();

    if cleaned.len() != 12 {
        return Err(format!(
            "MAC Address inválido '{}': esperado 12 dígitos hexadecimais (ex: AA:BB:CC:DD:EE:FF)",
            mac
        ));
    }

    let mut mac_bytes = [0u8; 6];
    for i in 0..6 {
        mac_bytes[i] = u8::from_str_radix(&cleaned[i * 2..i * 2 + 2], 16)
            .map_err(|e| format!("Erro ao converter byte hex do MAC: {e}"))?;
    }

    let mut packet = [0xFFu8; 102];
    for rep in 0..16 {
        let start = 6 + rep * 6;
        packet[start..start + 6].copy_from_slice(&mac_bytes);
    }

    Ok(packet)
}

/// Dispara o Magic Packet em broadcast global (255.255.255.255), broadcast direcionado da sub-rede
/// do IP alvo (ex: 192.0.2.255) e unicast (portas UDP 9 e 7).
pub fn send_wake_on_lan(mac: &str, target_ip: Option<&str>) -> Result<Vec<String>, String> {
    let packet = build_magic_packet(mac)?;

    let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
        .map_err(|e| format!("Falha ao abrir socket UDP para Wake-on-LAN: {e}"))?;
    socket
        .set_broadcast(true)
        .map_err(|e| format!("Falha ao habilitar SO_BROADCAST: {e}"))?;

    let mut destinations: Vec<Ipv4Addr> = vec![Ipv4Addr::BROADCAST];

    if let Some(ip_str) = target_ip {
        if let Ok(ip) = ip_str.parse::<Ipv4Addr>() {
            let octets = ip.octets();
            let subnet_bcast = Ipv4Addr::new(octets[0], octets[1], octets[2], 255);
            if !destinations.contains(&subnet_bcast) {
                destinations.push(subnet_bcast);
            }
            if !destinations.contains(&ip) {
                destinations.push(ip);
            }
        }
    }

    let mut sent_targets = Vec::new();
    for dest in destinations {
        for port in [9u16, 7u16] {
            let addr = SocketAddrV4::new(dest, port);
            if socket.send_to(&packet, addr).is_ok() {
                sent_targets.push(format!("{dest}:{port}"));
            }
        }
    }

    if sent_targets.is_empty() {
        return Err("Nenhum pacote UDP Wake-on-LAN pôde ser transmitido na interface atual".into());
    }

    Ok(sent_targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_magic_packet() {
        // RFC 7042 documentation MAC block (00:53:00:xx:xx:xx)
        let pkt = build_magic_packet("00:53:00:12:34:56").expect("packet válido");
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[0..6], &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(&pkt[6..12], &[0x00, 0x53, 0x00, 0x12, 0x34, 0x56]);
        assert_eq!(&pkt[96..102], &[0x00, 0x53, 0x00, 0x12, 0x34, 0x56]);
    }

    #[test]
    fn accepts_dash_separated_mac() {
        let pkt = build_magic_packet("00-53-00-12-34-56").expect("formato Windows ipconfig");
        assert_eq!(&pkt[6..12], &[0x00, 0x53, 0x00, 0x12, 0x34, 0x56]);
    }

    #[test]
    fn rejects_invalid_mac() {
        assert!(build_magic_packet("192.0.2.10").is_err());
    }
}
