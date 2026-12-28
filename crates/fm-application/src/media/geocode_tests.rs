use fm_settings::{MapGeocoder, MapSettings};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

const ANSWER: &str = r#"{"features":[
  {"geometry":{"coordinates":[5.12,52.09]},"properties":{"name":"Utrecht","city":"Utrecht","country":"Netherlands","extent":[5.0,52.2,5.2,52.0]}},
  {"geometry":{"coordinates":[500,52]},"properties":{"name":"off the earth"}},
  {"geometry":{"coordinates":[6.5,53.2]},"properties":{"street":"<b>Markt</b>","housenumber":"1"}}
]}"#;

/// Answers every request with `status` and `body`, recording the request heads.
async fn serve(status: &'static str, body: String) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buffer = vec![0_u8; 4096];
            let read = stream.read(&mut buffer).await.unwrap_or(0);
            record
                .lock()
                .expect("lock")
                .push(String::from_utf8_lossy(&buffer[..read]).into_owned());
            let head = format!(
                "HTTP/1.1 {status}\r\nLocation: http://127.0.0.1:{port}/elsewhere\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(body.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    (port, seen)
}

fn service(port: u16, online: bool, geocoder: MapGeocoder) -> GeocodeService {
    GeocodeService::new(Arc::new(Mutex::new(Settings {
        map: MapSettings {
            online_tiles: online,
            geocoder,
            geocoder_url: format!("http://127.0.0.1:{port}/api?key=k&q="),
            ..MapSettings::default()
        },
        ..Settings::default()
    })))
}

#[tokio::test]
async fn sends_only_the_query_and_reads_the_places() {
    let (port, seen) = serve("200 OK", ANSWER.to_owned()).await;
    let found = service(port, true, MapGeocoder::Custom)
        .search("  Utrecht & co ")
        .await
        .expect("search");
    assert_eq!(found.places.len(), 2);
    assert_eq!(found.places[0].name, "Utrecht");
    assert_eq!(found.places[0].detail, "Netherlands");
    assert_eq!(found.places[0].bounds, Some([5.0, 52.0, 5.2, 52.2]));
    assert_eq!(found.places[1].name, "<b>Markt</b> 1");
    assert!(found.attribution.contains("127.0.0.1"));

    let request = seen.lock().expect("lock")[0].clone();
    let line = request.lines().next().expect("request line");
    assert_eq!(line, "GET /api?key=k&q=Utrecht+%26+co&limit=8 HTTP/1.1");
    let head = request.to_ascii_lowercase();
    assert!(head.contains("user-agent: procyon/"));
    for absent in ["cookie:", "referer:", "accept-language:"] {
        assert!(!head.contains(absent), "{absent}");
    }
}

#[tokio::test]
async fn nothing_is_sent_when_search_is_off_or_the_query_is_unusable() {
    let (port, seen) = serve("200 OK", ANSWER.to_owned()).await;
    for off in [
        service(port, false, MapGeocoder::Custom),
        service(port, true, MapGeocoder::None),
    ] {
        assert!(matches!(
            off.search("Utrecht").await,
            Err(ApplicationError::PermissionDenied)
        ));
    }
    let on = service(port, true, MapGeocoder::Custom);
    assert!(on.search(" a ").await.is_err());
    assert!(on.search(&"a".repeat(201)).await.is_err());
    assert!(seen.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn requests_are_at_least_a_second_apart() {
    let (port, _) = serve("200 OK", ANSWER.to_owned()).await;
    let geocoder = service(port, true, MapGeocoder::Custom);
    let started = Instant::now();
    let (first, second) = tokio::join!(geocoder.search("one"), geocoder.search("two"));
    first.expect("first");
    second.expect("second");
    assert!(started.elapsed() >= MIN_INTERVAL);
}

#[tokio::test]
async fn redirects_errors_and_oversized_answers_are_refused() {
    for (status, body) in [
        ("302 Found", String::new()),
        ("429 Too Many Requests", String::new()),
        ("200 OK", "not json".to_owned()),
        ("200 OK", "[".repeat(100_000)),
        ("200 OK", " ".repeat(MAX_RESPONSE_BYTES + 1)),
    ] {
        let (port, seen) = serve(status, body).await;
        assert!(matches!(
            service(port, true, MapGeocoder::Custom)
                .search("here")
                .await,
            Err(ApplicationError::ProviderUnavailable)
        ));
        assert_eq!(seen.lock().expect("lock").len(), 1);
    }
}

#[test]
fn the_default_geocoder_is_credited_by_name() {
    let url = search_url(Url::parse(fm_settings::PHOTON_URL).expect("url"), "x y");
    assert_eq!(url.as_str(), "https://photon.komoot.io/api?q=x+y&limit=8");
    assert!(attribution(&url).contains("Photon"));
}
