use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::{auth, Fail, Server};

const POLICY: &str = "default-src 'self'; img-src 'self' blob: data:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

pub async fn guarded(State(server): State<Arc<Server>>, request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/api/");
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|info| info.0);
    let https = peer.is_some_and(|peer| auth::client(peer, request.headers()).1);
    let refused = match changes(request.method()) && !same_origin(request.headers()) {
        true => Some(Fail(StatusCode::FORBIDDEN, "That request came from another site.".into()).into_response()),
        false => peer
            .and_then(|peer| crate::reach::gate(&server, peer, request.headers(), request.uri().path()))
            .or_else(|| paced(&server, &request)),
    };
    let (started, zipped) = (Instant::now(), crate::pages::takes_gzip(request.headers()));
    let asked = timed().then(|| format!("{} {}", request.method(), request.uri().path()));
    let mut response = match refused {
        Some(refused) => refused,
        None => next.run(request).await,
    };

    let reach = server.store.setting("reach:address").filter(|text| !text.is_empty());
    tell(response.headers_mut(), https, reach.as_deref());
    keep_private(api, response.headers_mut());
    let mut response = if zipped { packed(response).await } else { response };
    took(response.headers_mut(), started, asked);
    response
}

fn timed() -> bool {
    static TIMED: OnceLock<bool> = OnceLock::new();
    *TIMED.get_or_init(|| std::env::var("NUMA_HOME_TIMING").is_ok_and(|value| !value.is_empty() && value != "0"))
}

fn took(headers: &mut HeaderMap, started: Instant, asked: Option<String>) {
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    if let Ok(value) = HeaderValue::from_str(&format!("total;dur={ms:.1}")) {
        headers.insert(HeaderName::from_static("server-timing"), value);
    }
    if let Some(asked) = asked {
        let size = headers.get(header::CONTENT_LENGTH).and_then(|value| value.to_str().ok()).unwrap_or("-");
        log::info!("timing: {asked} {ms:.1} ms, {size} bytes");
    }
}

async fn packed(response: Response) -> Response {
    let headers = response.headers();
    let json = headers.get(header::CONTENT_TYPE).is_some_and(|kind| kind.as_bytes().starts_with(b"application/json"));
    if !json || headers.contains_key(header::CONTENT_ENCODING) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return Fail::internal("an answer could not be read back to pack it").into_response();
    };
    if bytes.len() < 1024 {
        return Response::from_parts(parts, bytes.into());
    }
    let packed = crate::pages::gzip(&bytes);
    parts.headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    parts.headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    parts.headers.insert(header::CONTENT_LENGTH, HeaderValue::from(packed.len()));
    Response::from_parts(parts, packed.into())
}

fn keep_private(api: bool, headers: &mut HeaderMap) {
    let json = headers.get(header::CONTENT_TYPE).is_some_and(|kind| kind.as_bytes().starts_with(b"application/json"));
    if api && json {
        headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    }
}

fn tell(headers: &mut HeaderMap, https: bool, reach: Option<&str>) {
    let policy =
        reach.and_then(|address| HeaderValue::from_str(&format!("{POLICY}; connect-src 'self' {address}")).ok());
    headers.insert(header::CONTENT_SECURITY_POLICY, policy.unwrap_or(HeaderValue::from_static(POLICY)));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));

    headers
        .entry(HeaderName::from_static("x-robots-tag"))
        .or_insert(HeaderValue::from_static("noindex, noai, noimageai"));
    headers.entry("cross-origin-resource-policy").or_insert(HeaderValue::from_static("same-origin"));

    if https {
        headers.insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=31536000"));
    }
}

fn changes(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|value| value.to_str().ok()) else { return true };
    let Some((_, asked)) = origin.split_once("://") else { return false };
    let here = |name: &str| {
        headers.get(name).and_then(|value| value.to_str().ok()).is_some_and(|host| host.eq_ignore_ascii_case(asked))
    };
    here("host") || here("x-forwarded-host")
}

#[derive(Default)]
pub struct Pace(Mutex<HashMap<String, (f64, f64)>>);

const BUCKET: f64 = 3000.0;
const PER_SECOND: f64 = 100.0;

impl Pace {

    fn take(&self, key: &str, cost: f64, now: f64) -> Result<(), u64> {
        let mut buckets = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

        if buckets.len() > 10_000 {
            buckets.retain(|_, (left, at)| *left + (now - *at) * PER_SECOND < BUCKET);
        }
        let (left, at) = buckets.entry(key.to_string()).or_insert((BUCKET, now));
        *left = (*left + (now - *at) * PER_SECOND).min(BUCKET);
        *at = now;
        if *left <= 0.0 {
            return Err((-*left / PER_SECOND).ceil().max(1.0) as u64);
        }
        *left -= cost;
        Ok(())
    }
}

fn cost(path: &str, query: Option<&str>) -> Option<f64> {
    if path == "/api/v1/photos/zip" {
        let ids = query.and_then(|query| query.split('&').find_map(|pair| pair.strip_prefix("ids="))).unwrap_or("");
        return Some(25.0 * ids.split([',', '%']).filter(|id| !id.is_empty()).count().max(1) as f64);
    }

    if path.starts_with("/api/v1/albums/") && path.ends_with("/export") {
        return Some(25.0);
    }

    if path.starts_with("/api/v1/albums/") && path.ends_with("/card") {
        return Some(20.0);
    }
    let rest = path.strip_prefix("/api/v1/photos/")?;
    match rest.rsplit_once('/')?.1 {
        "thumb" => Some(1.0),
        "preview" | "jpeg" => Some(4.0),
        "original" => Some(25.0),
        "video" | "live" => Some(25.0),
        _ => None,
    }
}

fn paced(server: &Server, request: &Request) -> Option<Response> {
    let cost = cost(request.uri().path(), request.uri().query())?;
    let session = auth::digest(&auth::presented(request.headers())?);

    if !server.seen.live(&session) && !server.store.has_session(&session) {
        return None;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    let wait = server.pace.take(&session, cost, now).err()?;
    let mut refused = Fail(
        StatusCode::TOO_MANY_REQUESTS,
        format!("Too many photographs asked for at once. {}", auth::try_again(wait as i64)),
    )
    .into_response();
    refused.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(wait));
    Some(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_keep_a_pace() {
        let pace = Pace::default();
        for _ in 0..3000 {
            assert!(pace.take("a", 1.0, 0.0).is_ok());
        }
        assert!(pace.take("a", 1.0, 0.0).is_err(), "the bucket is empty");
        assert!(pace.take("b", 1.0, 0.0).is_ok(), "another session has its own");
        assert!(pace.take("a", 1.0, 0.5).is_ok(), "half a second fills 50");
        assert!(pace.take("c", 25.0 * 500.0, 0.0).is_ok(), "a big zip goes once");
        assert_eq!(pace.take("c", 1.0, 1.0), Err(94), "and waits till the debt is paid");
        assert_eq!(cost("/api/v1/photos/12/thumb", Some("edge=512")), Some(1.0));
        assert_eq!(cost("/api/v1/photos/12/original", None), Some(25.0));
        assert_eq!(cost("/api/v1/photos/12/video", None), Some(25.0));
        assert_eq!(cost("/api/v1/photos/12/live", None), Some(25.0));
        assert_eq!(cost("/api/v1/photos/12/jpeg", Some("edge=2048")), Some(4.0));
        assert_eq!(cost("/api/v1/photos/zip", Some("ids=1,2,3&as=jpeg")), Some(75.0));
        assert_eq!(cost("/api/v1/albums/abc/export", Some("folders=day")), Some(25.0));
        assert_eq!(cost("/api/v1/photos/12", None), None);
        assert_eq!(cost("/api/v1/timeline", None), None);
    }

    #[test]
    fn what_every_answer_says() {
        let mut headers = HeaderMap::new();
        tell(&mut headers, false, None);
        assert!(!headers.contains_key(header::STRICT_TRANSPORT_SECURITY), "plain http must not pin https");
        assert_eq!(headers["x-robots-tag"], "noindex, noai, noimageai");
        assert_eq!(headers["cross-origin-resource-policy"], "same-origin");
        tell(&mut headers, true, None);
        assert_eq!(headers[header::STRICT_TRANSPORT_SECURITY], "max-age=31536000");
        assert_eq!(headers[header::CONTENT_SECURITY_POLICY], POLICY);
        tell(&mut headers, true, Some("https://photos.example.com"));
        assert_eq!(
            headers[header::CONTENT_SECURITY_POLICY],
            format!("{POLICY}; connect-src 'self' https://photos.example.com"),
            "the check of the saved address"
        );
        let mut headers = HeaderMap::new();
        headers.insert("x-robots-tag", HeaderValue::from_static("noindex, noimageindex"));
        tell(&mut headers, false, None);
        assert_eq!(headers["x-robots-tag"], "noindex, noimageindex");
    }

    #[test]
    fn json_of_the_api_is_not_kept() {
        let mut json = HeaderMap::new();
        json.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let mut own = json.clone();
        own.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=5"));
        let (mut page, mut other) = (json.clone(), json.clone());
        keep_private(true, &mut json);
        keep_private(true, &mut own);
        keep_private(false, &mut page);
        other.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
        keep_private(true, &mut other);
        assert_eq!(json[header::CACHE_CONTROL], "no-store");
        assert_eq!(own[header::CACHE_CONTROL], "private, max-age=5");
        assert!(!page.contains_key(header::CACHE_CONTROL) && !other.contains_key(header::CACHE_CONTROL));
    }

    #[test]
    fn origin_must_be_here() {
        let headers = |pairs: &[(&'static str, &str)]| {
            let mut map = HeaderMap::new();
            pairs.iter().for_each(|(name, value)| drop(map.insert(*name, value.parse().unwrap())));
            map
        };
        assert!(same_origin(&headers(&[("host", "nas.local:8283"), ("origin", "http://nas.local:8283")])));
        assert!(same_origin(&headers(&[("host", "nas.local:8283")])), "an app sends none");
        assert!(
            !same_origin(&headers(&[("host", "nas.local:8283"), ("origin", "http://nas.local:5000")])),
            "another service on the NAS"
        );
        assert!(!same_origin(&headers(&[("host", "nas.local:8283"), ("origin", "null")])));
        assert!(same_origin(&headers(&[
            ("host", "127.0.0.1:8283"),
            ("x-forwarded-host", "photos.example.org"),
            ("origin", "https://photos.example.org")
        ])));
        assert!(changes(&Method::POST) && changes(&Method::DELETE) && !changes(&Method::GET));
    }

    #[test]
    fn only_a_live_session_has_a_bucket() {
        use crate::share::tests::http::{ask, fixture};
        let fixture = fixture();
        let held = |token: &str| fixture.server.pace.0.lock().unwrap().contains_key(&auth::digest(token));
        assert_eq!(
            ask("GET", &format!("/api/v1/photos/{}/thumb", fixture.ids[0]), Some("made-up"), "", "").status,
            401
        );
        assert!(!held("made-up"));
        assert_eq!(
            ask("GET", &format!("/api/v1/photos/{}/thumb", fixture.ids[0]), Some(&fixture.sam), "", "").status,
            200
        );
        assert!(held(&fixture.sam));
    }
}
