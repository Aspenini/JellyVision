//! Hands the server's media to the player from an address on this computer.
//!
//! The player's network code varies with how its library was built: the common Windows build
//! trusts no certificate authority, and accepts any site's certificate for any other when given
//! some. Fetching through [`Client`] instead means one set of rules for every connection, and
//! that the sign-in token never leaves this process.

use jellyvision_api::{Client, Url};
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

pub(crate) struct Relay {
    listener: TcpListener,
    /// `/` and 128 random bits. Other programs here can reach the port but not guess this.
    secret: Arc<str>,
    /// Everything before the path of a server address.
    address: String,
}

impl Relay {
    pub async fn open() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
        let secret = bytes.iter().fold(String::from("/"), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        });
        let address = format!("http://{}{secret}", listener.local_addr()?);
        Ok(Self { listener, secret: secret.into(), address })
    }

    /// Where the player finds what the server has at `url`. Addresses relative to it, as in HLS
    /// playlists, keep working.
    pub fn address(&self) -> Address {
        Address(self.address.clone())
    }

    /// Dropping the future closes every connection.
    pub async fn serve(self, client: Client) {
        let mut open = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        let (client, secret) = (client.clone(), self.secret.clone());
                        // A player that hangs up mid-file is a seek, not an error.
                        open.spawn(async move { drop(answer(stream, &client, &secret).await) });
                    }
                    // Out of sockets, say. Trying again at once would only spin.
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                },
                Some(_) = open.join_next() => {}
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct Address(String);

impl Address {
    pub fn of(&self, url: &Url) -> String {
        let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
        format!("{}{}{query}", self.0, url.path())
    }
}

async fn answer(mut stream: TcpStream, client: &Client, secret: &str) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let (reader, mut writer) = stream.split();
    let mut lines = BufReader::new(reader.take(16 * 1024)).lines();
    let first = lines.next_line().await?.unwrap_or_default();
    let mut range = None;
    while let Some(line) = lines.next_line().await?.filter(|l| !l.is_empty()) {
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_owned());
        }
    }
    let path = first
        .strip_prefix("GET ")
        .and_then(|l| l.split(' ').next())
        .and_then(|p| p.strip_prefix(secret))
        .filter(|p| p.starts_with('/'));
    let Some(path) = path else { return refuse(&mut writer, "404 Not Found").await };
    let Ok(mut media) = client.media(path, range.as_deref()).await else {
        return refuse(&mut writer, "502 Bad Gateway").await;
    };
    let mut head = format!("HTTP/1.1 {} Relayed\r\nConnection: close\r\n", media.status);
    for (name, value) in &media.headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes()).await?;
    // Waiting for the player here is what keeps a paused film from being downloaded whole.
    while let Ok(Some(chunk)) = media.chunk().await {
        writer.write_all(&chunk).await?;
    }
    writer.shutdown().await
}

async fn refuse(writer: &mut (impl AsyncWriteExt + Unpin), status: &str) -> std::io::Result<()> {
    writer.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    writer.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyvision_api::{Device, normalize_server_url};

    async fn ask(address: &str, extra: &str) -> String {
        let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).await.unwrap();
        stream.write_all(format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n").as_bytes()).await.unwrap();
        let mut all = String::new();
        stream.read_to_string(&mut all).await.unwrap();
        all
    }

    #[tokio::test]
    async fn media_passes_through_signed_in_and_only_for_those_who_know_the_address() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/jellyfin", server.local_addr().unwrap());
        let seen = tokio::spawn(async move {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            let answer =
                b"HTTP/1.1 206 Partial\r\nContent-Length: 3\r\nContent-Range: bytes 2-4/9\r\nX-Other: 1\r\n\r\ncde";
            stream.write_all(answer).await.unwrap();
            String::from_utf8(head).unwrap()
        });
        let device = Device { name: "PC".into(), id: "d".into(), version: "1".into() };
        let client = Client::new(normalize_server_url(&base).unwrap(), device).unwrap().signed_in("u", "tok");
        let url = client.resolve("Videos/1/main.m3u8?a=b%20c").unwrap();
        let relay = Relay::open().await.unwrap();
        let address = relay.address().of(&url);
        assert!(!address.contains("tok"));
        let port = address.split('/').nth(2).unwrap().to_owned();
        let serving = tokio::spawn(relay.serve(client));

        let answer = ask(&address, "Range: bytes=2-4\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 206") && answer.ends_with("\r\n\r\ncde"), "{answer}");
        assert!(answer.contains("content-range: bytes 2-4/9") && !answer.contains("X-Other"), "{answer}");
        let request = seen.await.unwrap().to_lowercase();
        assert!(request.starts_with("get /jellyfin/videos/1/main.m3u8?a=b%20c http"), "{request}");
        assert!(request.contains("range: bytes=2-4") && request.contains(r#"token="tok""#), "{request}");

        assert!(ask(&format!("http://{port}/jellyfin/Videos/1"), "").await.starts_with("HTTP/1.1 404"));
        // The server has gone by now.
        assert!(ask(&address, "").await.starts_with("HTTP/1.1 502"));
        serving.abort();
    }

    /// Needs the internet, so it only runs when asked for.
    #[tokio::test]
    #[ignore]
    async fn only_the_right_certificate_will_do() {
        let check = async |site: &str| {
            let device = Device { name: "PC".into(), id: "d".into(), version: "1".into() };
            let url = normalize_server_url(site).unwrap();
            let relay = Relay::open().await.unwrap();
            let address = relay.address().of(&url);
            let _serving = tokio::spawn(relay.serve(Client::new(url, device).unwrap()));
            ask(&address, "").await[9..12].to_owned()
        };
        let sites = [
            "https://example.com",
            "https://github.com",
            "https://wrong.host.badssl.com",
            "https://self-signed.badssl.com",
            "https://expired.badssl.com",
        ];
        let (a, b, c, d, e) =
            tokio::join!(check(sites[0]), check(sites[1]), check(sites[2]), check(sites[3]), check(sites[4]));
        assert_eq!([a, b, c, d, e], ["200", "200", "502", "502", "502"]);
    }
}
