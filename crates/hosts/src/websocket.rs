use crate::{Result, http};
use std::{
    net::{TcpStream, ToSocketAddrs},
    time::Duration,
};
use tungstenite::{WebSocket, client::IntoClientRequest, http::HeaderValue};

pub(crate) fn connect(
    host: &str,
    port: u16,
    resource: &str,
    user_agent: &'static str,
    port_in_host_header: bool,
) -> Result<WebSocket<TcpStream>> {
    let url = url::Url::parse(&http::url(host, "")).map_err(|e| http::error(e.to_string()))?;
    let host = url.host_str().ok_or_else(|| http::error("Missing WebSocket address"))?;
    let addresses = (host.trim_matches(['[', ']']), port).to_socket_addrs().map_err(|e| http::error(e.to_string()))?;
    let timeout = Duration::from_secs(5);
    let mut failure = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(socket) => {
                socket.set_read_timeout(Some(timeout)).map_err(|e| http::error(e.to_string()))?;
                socket.set_write_timeout(Some(timeout)).map_err(|e| http::error(e.to_string()))?;
                let mut request = format!("ws://{host}:{port}{resource}")
                    .into_client_request()
                    .map_err(|e| http::error(e.to_string()))?;
                request.headers_mut().insert("User-Agent", HeaderValue::from_static(user_agent));
                if !port_in_host_header {
                    request
                        .headers_mut()
                        .insert("Host", HeaderValue::from_str(host).map_err(|e| http::error(e.to_string()))?);
                }
                return tungstenite::client(request, socket).map(|(ws, _)| ws).map_err(|e| http::error(e.to_string()));
            }
            Err(e) => failure = Some(e),
        }
    }
    Err(http::error(failure.map_or_else(|| "Could not connect to WebSocket".into(), |e| e.to_string())))
}
