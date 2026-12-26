//! Puerta única de acceso a las demos (`*.demos.architechia.co`): solo entra el equipo (roles SUPERADMIN y ADMIN
//! del portal). Nginx pregunta a `/api/demo-gate/verify` (auth_request) en cada petición; sin cookie válida manda
//! al visitante a `/api/demo-gate/entrar` (en el portal), que usa la sesión del portal para emitir un ticket de 60 s
//! atado a la demo; `/api/demo-gate/callback` (en la demo) lo canjea por la cookie `demo_gate` (8 h, compartida por
//! todo `.demos.architechia.co`, firmada con HMAC derivado de NEXTAUTH_SECRET). No hay base de datos ni cuentas nuevas.
use std::collections::HashMap;

use axum::{
    extract::{Query, RawQuery, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::{
    session::{descifrar_token, token_de_cabecera},
    state::AppState,
};

const DOMINIO: &str = ".demos.architechia.co";
const COOKIE: &str = "demo_gate";
const VIDA_COOKIE_S: i64 = 8 * 3600;
const VIDA_TICKET_S: i64 = 60;
const ROLES: [&str; 2] = ["SUPERADMIN", "ADMIN"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/demo-gate/verify", get(verificar))
        .route("/api/demo-gate/entrar", get(entrar))
        .route("/api/demo-gate/callback", get(callback))
}

fn ahora() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn url_base() -> String {
    std::env::var("NEXTAUTH_URL").unwrap_or_else(|_| "https://portal.architechia.co".into()).trim_end_matches('/').to_string()
}

fn clave(secreto: &str) -> Vec<u8> {
    Sha256::digest(format!("demo-gate:v1:{secreto}").as_bytes()).to_vec()
}

fn emitir(secreto: &str, tipo: &str, host: &str, email: &str, vida_s: i64) -> String {
    let carga = format!("{tipo}|{host}|{email}|{}", ahora() + vida_s);
    let mut m = Hmac::<Sha256>::new_from_slice(&clave(secreto)).expect("hmac acepta cualquier largo");
    m.update(carga.as_bytes());
    format!("{}.{}", URL_SAFE_NO_PAD.encode(&carga), URL_SAFE_NO_PAD.encode(m.finalize().into_bytes()))
}

/// `(tipo, host, email)` si la firma es válida y no venció.
fn leer(secreto: &str, token: &str) -> Option<(String, String, String)> {
    let (c, f) = token.split_once('.')?;
    let carga = URL_SAFE_NO_PAD.decode(c).ok()?;
    let firma = URL_SAFE_NO_PAD.decode(f).ok()?;
    let mut m = Hmac::<Sha256>::new_from_slice(&clave(secreto)).ok()?;
    m.update(&carga);
    m.verify_slice(&firma).ok()?;
    let texto = String::from_utf8(carga).ok()?;
    let mut p = texto.splitn(4, '|');
    let (tipo, host, email, exp) = (p.next()?, p.next()?, p.next()?, p.next()?);
    if exp.parse::<i64>().ok()? <= ahora() {
        return None;
    }
    Some((tipo.into(), host.into(), email.into()))
}

fn host_valido(h: &str) -> bool {
    let Some(sub) = h.strip_suffix(DOMINIO) else { return false };
    sub.len() <= 90
        && sub.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        && sub.split('.').all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-'))
}

fn ruta_segura(r: &str) -> String {
    if r.starts_with('/') && !r.starts_with("//") && !r.contains('\\') && !r.contains('\r') && !r.contains('\n') && r.len() <= 2000 {
        r.to_string()
    } else {
        "/".to_string()
    }
}

fn pct(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// `d=<host>&r=<ruta con su propia query>`: `r` va al final y puede traer `?` y `&` sin escapar (lo arma nginx).
fn separar(raw: &str) -> (String, String) {
    let (d, r) = match raw.split_once("&r=") {
        Some((a, b)) => (a, b),
        None => (raw, ""),
    };
    (d.strip_prefix("d=").unwrap_or("").to_string(), r.to_string())
}

fn cookie_de(cab: &HeaderMap, nombre: &str) -> Option<String> {
    let h = cab.get(header::COOKIE)?.to_str().ok()?;
    h.split(';').filter_map(|c| c.trim().split_once('=')).find(|(k, _)| *k == nombre).map(|(_, v)| v.to_string())
}

fn redirigir(url: &str, cookie: Option<String>) -> Response {
    let mut r = (StatusCode::FOUND, [(header::LOCATION, url.to_string()), (header::CACHE_CONTROL, "no-store".into())]).into_response();
    if let Some(c) = cookie.and_then(|c| header::HeaderValue::from_str(&c).ok()) {
        r.headers_mut().append(header::SET_COOKIE, c);
    }
    r
}

fn pagina(codigo: StatusCode, titulo: &str, texto: &str) -> Response {
    let html = format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>{titulo}</title><body style=\"font:16px system-ui,sans-serif;max-width:32rem;margin:3rem auto;padding:0 1rem;color:#111\"><h1>{titulo}</h1><p>{texto}</p><p><a href=\"https://portal.architechia.co\">Ir al portal</a></p>"
    );
    (codigo, [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], html).into_response()
}

/// auth_request de nginx: 200 si la cookie vale para el equipo; 401 si no. Las peticiones OPTIONS (CORS) pasan, porque
/// el navegador no manda cookies en la comprobación previa.
async fn verificar(State(st): State<AppState>, cab: HeaderMap) -> Response {
    let host = cab.get("x-demo-host").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if !host_valido(&host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if cab.get("x-original-method").and_then(|v| v.to_str().ok()) == Some("OPTIONS") {
        return StatusCode::OK.into_response();
    }
    match cookie_de(&cab, COOKIE).and_then(|t| leer(&st.cfg.nextauth_secret, &t)) {
        Some((tipo, _, email)) if tipo == "c" => (StatusCode::OK, [("x-gate-user", email)]).into_response(),
        _ => StatusCode::UNAUTHORIZED.into_response(),
    }
}

/// En el portal: con la sesión del portal de un SUPERADMIN/ADMIN emite el ticket y vuelve a la demo.
async fn entrar(State(st): State<AppState>, RawQuery(raw): RawQuery, cab: HeaderMap) -> Response {
    let (host, ruta) = separar(&raw.unwrap_or_default());
    let host = host.to_lowercase();
    if !host_valido(&host) {
        return pagina(StatusCode::BAD_REQUEST, "Dirección no válida", "Esa dirección no es una demo de ArchiTechIA.");
    }
    let ruta = ruta_segura(&ruta);
    let claims = cab.get(header::COOKIE).and_then(|h| h.to_str().ok()).and_then(token_de_cabecera).and_then(|t| descifrar_token(&t, &st.cfg.nextauth_secret));
    let Some(claims) = claims else {
        let esta = format!("{}/api/demo-gate/entrar?d={host}&r={ruta}", url_base());
        return redirigir(&format!("{}/login?callbackUrl={}", url_base(), pct(&esta)), None);
    };
    let (rol, email) = (claims["role"].as_str().unwrap_or(""), claims["email"].as_str().unwrap_or("").to_lowercase());
    if !ROLES.contains(&rol) || email.is_empty() {
        return pagina(StatusCode::FORBIDDEN, "Demo solo para el equipo", "Esta demo es solo para el equipo de ArchiTechIA. Tu cuenta no tiene acceso. Si deberías tenerlo, pide a un administrador que revise tu rol.");
    }
    let ticket = emitir(&st.cfg.nextauth_secret, "t", &host, &email, VIDA_TICKET_S);
    redirigir(&format!("https://{host}/_gate/callback?t={}&r={}", pct(&ticket), pct(&ruta)), None)
}

/// En la demo (Host = la demo): canjea el ticket por la cookie de 8 h y vuelve a la ruta pedida.
async fn callback(State(st): State<AppState>, cab: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    let host = cab.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("").split(':').next().unwrap_or("").to_lowercase();
    let valido = q.get("t").and_then(|t| leer(&st.cfg.nextauth_secret, t)).filter(|(tipo, h, _)| tipo == "t" && *h == host && host_valido(h));
    let Some((_, _, email)) = valido else {
        return pagina(StatusCode::FORBIDDEN, "El acceso caducó", "El enlace de entrada ya no vale. Vuelve a abrir la demo para entrar de nuevo.");
    };
    let galleta = emitir(&st.cfg.nextauth_secret, "c", "", &email, VIDA_COOKIE_S);
    let c = format!("{COOKIE}={galleta}; Domain={DOMINIO}; Path=/; Max-Age={VIDA_COOKIE_S}; HttpOnly; Secure; SameSite=Lax");
    redirigir(&ruta_segura(q.get("r").map(String::as_str).unwrap_or("/")), Some(c))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ticket_ida_y_vuelta() {
        let t = emitir("secreto", "t", "a.demos.architechia.co", "x@architechia.co", 60);
        assert_eq!(leer("secreto", &t), Some(("t".into(), "a.demos.architechia.co".into(), "x@architechia.co".into())));
    }

    #[test]
    fn rechaza_manipulado_otro_secreto_y_vencido() {
        let t = emitir("secreto", "c", "", "x@architechia.co", 60);
        assert!(leer("otro", &t).is_none());
        let (c, f) = t.split_once('.').unwrap();
        let mut mala = URL_SAFE_NO_PAD.decode(c).unwrap();
        mala.extend_from_slice(b"x");
        assert!(leer("secreto", &format!("{}.{f}", URL_SAFE_NO_PAD.encode(mala))).is_none());
        assert!(leer("secreto", &emitir("secreto", "c", "", "x@architechia.co", -5)).is_none());
        assert!(leer("secreto", "basura").is_none());
    }

    #[test]
    fn hosts_y_rutas() {
        assert!(host_valido("fidelia-retencion.demos.architechia.co"));
        assert!(!host_valido("demos.architechia.co"));
        assert!(!host_valido("evil.com"));
        assert!(!host_valido("x.demos.architechia.co.evil.com"));
        assert!(!host_valido("A.demos.architechia.co"));
        assert!(!host_valido("..demos.architechia.co"));
        assert_eq!(ruta_segura("/a/b?c=1&d=2"), "/a/b?c=1&d=2");
        assert_eq!(ruta_segura("//evil.com"), "/");
        assert_eq!(ruta_segura("https://evil.com"), "/");
        assert_eq!(ruta_segura("/\\evil.com"), "/");
    }

    #[test]
    fn separa_la_query_cruda() {
        assert_eq!(separar("d=a.demos.architechia.co&r=/x?y=1&z=2"), ("a.demos.architechia.co".into(), "/x?y=1&z=2".into()));
        assert_eq!(separar("d=a.demos.architechia.co"), ("a.demos.architechia.co".into(), "".into()));
        assert_eq!(pct("/x?y=1&z=a b"), "%2Fx%3Fy%3D1%26z%3Da%20b");
    }
}
