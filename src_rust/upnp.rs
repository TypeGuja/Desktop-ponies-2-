//! Automatic TCP port mapping on compatible home routers, so the game can
//! show a public address without asking the player to configure forwarding.

use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct PortMapping {
    pub external_ip: String,
    pub external_port: u16,
    router_control_url: String,
    service_type: String,
}

fn xml_value<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let tail = xml.split_once(&open)?.1;
    Some(tail.split_once(&close)?.0.trim())
}

fn discover_router() -> Result<(String, Ipv4Addr), String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("Не удалось найти роутер: {}", e))?;
    socket.set_read_timeout(Some(Duration::from_millis(1800))).ok();
    let search = concat!(
        "M-SEARCH * HTTP/1.1\r\n",
        "HOST: 239.255.255.250:1900\r\n",
        "MAN: \"ssdp:discover\"\r\n",
        "MX: 2\r\n",
        "ST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n\r\n"
    );
    socket.send_to(search.as_bytes(), "239.255.255.250:1900").map_err(|e| format!("Роутер не ответил на поиск UPnP: {}", e))?;
    let mut packet = [0u8; 8192];
    let (n, peer) = socket.recv_from(&mut packet).map_err(|_| "Роутер не ответил на UPnP. Проверьте, включён ли UPnP в настройках роутера.".to_string())?;
    let response = String::from_utf8_lossy(&packet[..n]);
    let location = response.lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("location").then(|| value.trim().to_string())
        })
        .ok_or_else(|| "Ответ роутера UPnP не содержит адрес управления".to_string())?;
    let route_probe = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    route_probe.connect(peer)
        .map_err(|e| format!("Не удалось определить адрес компьютера в локальной сети: {}", e))?;
    let internal = match route_probe.local_addr().map_err(|e| e.to_string())?.ip() {
        std::net::IpAddr::V4(ip) => ip,
        _ => return Err("UPnP требует IPv4 в локальной сети".to_string()),
    };
    Ok((location, internal))
}

fn resolve_control_url(location: &str, path: &str) -> Result<String, String> {
    if path.starts_with("http://") || path.starts_with("https://") { return Ok(path.to_string()); }
    let origin_end = location.find("://").map(|i| i + 3).ok_or("Некорректный адрес роутера")?;
    let host_end = location[origin_end..].find('/').map(|i| origin_end + i).unwrap_or(location.len());
    let origin = &location[..host_end];
    if path.starts_with('/') { return Ok(format!("{}{}", origin, path)); }
    let base = location.rfind('/').map(|i| &location[..=i]).unwrap_or(location);
    Ok(format!("{}{}", base, path))
}

fn find_service(xml: &str) -> Option<(String, String)> {
    let mut rest = xml;
    while let Some((_, tail)) = rest.split_once("<service>") {
        let (service, remaining) = tail.split_once("</service>")?;
        let Some(kind) = xml_value(service, "serviceType") else { rest = remaining; continue; };
        if kind.contains(":WANIPConnection:") || kind.contains(":WANPPPConnection:") {
            let Some(path) = xml_value(service, "controlURL") else { rest = remaining; continue; };
            return Some((kind.to_string(), path.to_string()));
        }
        rest = remaining;
    }
    None
}

fn soap(control_url: &str, service: &str, action: &str, body: &str) -> Result<String, String> {
    let envelope = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{body}</u:{action}></s:Body></s:Envelope>"
    );
    let response = ureq::post(control_url)
        .timeout(Duration::from_secs(3))
        .set("Content-Type", "text/xml; charset=\"utf-8\"")
        .set("SOAPACTION", &format!("\"{}#{}\"", service, action))
        .send_string(&envelope)
        .map_err(|e| format!("Роутер не выполнил UPnP-команду {}: {}", action, e))?;
    response.into_string().map_err(|e| format!("Не удалось прочитать ответ роутера: {}", e))
}

pub fn open_tcp_port(port: u16) -> Result<PortMapping, String> {
    let (location, internal_ip) = discover_router()?;
    let response = ureq::get(&location)
        .timeout(Duration::from_secs(3))
        .call()
        .map_err(|e| format!("Не удалось прочитать настройки UPnP роутера: {}", e))?;
    let description = response.into_string()
        .map_err(|e| format!("Не удалось прочитать настройки UPnP роутера: {}", e))?;
    let (service_type, control_path) = find_service(&description)
        .ok_or_else(|| "Роутер не предлагает WANIPConnection/WANPPPConnection для UPnP".to_string())?;
    let control_url = resolve_control_url(&location, &control_path)?;
    let body = format!(
        "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>TCP</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{internal_ip}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>Desktop Ponies</NewPortMappingDescription><NewLeaseDuration>3600</NewLeaseDuration>"
    );
    let response = soap(&control_url, &service_type, "GetExternalIPAddress", "")?;
    let external_ip = xml_value(&response, "NewExternalIPAddress")
        .ok_or_else(|| "Роутер не сообщил внешний IP".to_string())?
        .to_string();
    if external_ip.is_empty() || external_ip == "0.0.0.0" {
        return Err("Роутер не получил внешний IPv4 от провайдера".to_string());
    }
    let parsed_ip: Ipv4Addr = external_ip.parse().map_err(|_| "Роутер сообщил некорректный IPv4 адрес".to_string())?;
    let [a, b, _, _] = parsed_ip.octets();
    if parsed_ip.is_private() || parsed_ip.is_loopback() || parsed_ip.is_link_local()
        || parsed_ip.is_unspecified() || parsed_ip.is_multicast()
        || (a == 100 && (64..=127).contains(&b))
    {
        return Err("Провайдер не выдал публичный IPv4 (возможно, используется CGNAT)".to_string());
    }
    soap(&control_url, &service_type, "AddPortMapping", &body)?;
    Ok(PortMapping { external_ip, external_port: port, router_control_url: control_url, service_type })
}

pub fn close_tcp_port(mapping: PortMapping) {
    let body = format!(
        "<NewRemoteHost></NewRemoteHost><NewExternalPort>{}</NewExternalPort><NewProtocol>TCP</NewProtocol>",
        mapping.external_port
    );
    let _ = soap(&mapping.router_control_url, &mapping.service_type, "DeletePortMapping", &body);
}
