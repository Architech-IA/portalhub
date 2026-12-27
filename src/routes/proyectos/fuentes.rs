//! Tipografías importadas para la demo. El archivo se sirve en una dirección pública para que la demo pueda cargarlo desde su propio dominio.

use axum::{http::header, response::{IntoResponse, Response}};
use base64::{engine::general_purpose::STANDARD, Engine};

use super::*;

const MAX_BYTES: usize = 5 * 1024 * 1024;
const MAX_ARCHIVOS: i64 = 40;

/// El formato sale del contenido del archivo, no de su nombre.
fn formato(b: &[u8]) -> Option<&'static str> {
    match b.get(..4)? {
        b"wOF2" => Some("woff2"),
        b"wOFF" => Some("woff"),
        b"OTTO" => Some("otf"),
        [0, 1, 0, 0] | b"true" => Some("ttf"),
        _ => None,
    }
}

/// «400» o, en una tipografía variable, «100 900».
fn peso_ok(p: &str) -> bool {
    let n: Vec<u16> = p.split(' ').filter_map(|x| x.parse().ok()).filter(|x| (1..=1000).contains(x)).collect();
    n.len() == p.split(' ').count() && (n.len() == 1 || n.len() == 2 && n[0] < n[1])
}

/// El nombre acaba dentro de un CSS: solo letras, números, espacios y guiones.
fn familia_ok(f: &str) -> bool {
    !f.is_empty() && f.chars().count() <= 60 && f.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

async fn lista(st: &AppState, id: &str) -> Result<Value, ApiError> {
    Ok(fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 'familia', familia, 'peso', peso, 'cursiva', cursiva, 'formato', formato, 'archivo', archivo, 'bytes', bytes, 'creadoPorNombre', "creadoPorNombre") ORDER BY familia, cursiva, peso), '[]'::jsonb)
           FROM "ProyectoFuente" WHERE "solucionId" = $1 AND NOT oculta"#,
        &[B::T(id.into())],
    )
    .await?)
}

async fn exigir(st: &AppState, o: &Opcional, id: &str) -> Result<Usuario, ApiError> {
    let u = usuario(o)?;
    if !super::ia::puede_escribir(st, id, &u.id).await {
        return Err(ApiError::forbidden("En este proyecto solo la persona asignada o un administrador puede cambiar las tipografías"));
    }
    Ok(u)
}

pub(super) async fn listar(State(st): State<AppState>, o: Opcional, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    usuario(&o)?;
    Ok(Json(lista(&st, &id).await?))
}

pub(super) async fn subir(State(st): State<AppState>, o: Opcional, Path(id): Path<String>, mut mp: Multipart) -> ApiResult<Json<Value>> {
    let u = exigir(&st, &o, &id).await?;
    if !solucion_existe(&st, &id).await? {
        return Err(no_encontrado("Proyecto"));
    }
    let (mut archivo, mut familia, mut peso, mut cursiva) = (None, String::new(), String::new(), false);
    while let Some(c) = mp.next_field().await.map_err(|_| ApiError::bad_request("No se pudo leer el archivo"))? {
        match c.name() {
            Some("file") => {
                let nombre: String = c.file_name().unwrap_or("fuente").chars().take(150).collect();
                archivo = Some((nombre, c.bytes().await.map_err(|_| ApiError::bad_request("No se pudo leer el archivo"))?));
            }
            Some("familia") => familia = c.text().await.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" "),
            Some("peso") => peso = c.text().await.unwrap_or_default(),
            Some("cursiva") => cursiva = c.text().await.unwrap_or_default() == "1",
            _ => {}
        }
    }
    let Some((nombre, b)) = archivo else { return Err(ApiError::bad_request("Archivo requerido")) };
    if b.len() > MAX_BYTES {
        return Err(ApiError::bad_request(format!("«{nombre}» supera los 5 MB")));
    }
    let Some(f) = formato(&b) else { return Err(ApiError::bad_request(format!("«{nombre}» no es una tipografía TTF, OTF, WOFF o WOFF2"))) };
    if !familia_ok(&familia) {
        return Err(ApiError::bad_request("El nombre de la tipografía solo lleva letras, números, espacios y guiones (máximo 60)"));
    }
    if !peso_ok(&peso) {
        return Err(ApiError::bad_request("El grosor debe ser un número como 400, o un rango como 100 900"));
    }
    if fetch_json(&st.pool, r#"SELECT to_jsonb(COUNT(*)) FROM "ProyectoFuente" WHERE "solucionId" = $1 AND NOT oculta"#, &[B::T(id.clone())]).await?.as_i64() >= Some(MAX_ARCHIVOS) {
        return Err(ApiError::bad_request(format!("El proyecto ya tiene {MAX_ARCHIVOS} archivos de tipografía: quita alguno")));
    }
    // El mismo grosor de la misma familia se reemplaza
    exec(&st.pool, r#"UPDATE "ProyectoFuente" SET oculta = true WHERE "solucionId" = $1 AND lower(familia) = lower($2) AND peso = $3 AND cursiva = $4"#, &[B::T(id.clone()), B::T(familia.clone()), B::T(peso.clone()), B::Bo(cursiva)]).await?;
    exec(
        &st.pool,
        r#"INSERT INTO "ProyectoFuente" (id, "solucionId", familia, peso, cursiva, formato, archivo, bytes, datos, "creadoPorNombre") VALUES ($1, $2, $3, $4, $5, $6, $7, $8::int, decode($9, 'base64'), $10)"#,
        &[B::T(new_id()), B::T(id.clone()), B::T(familia), B::T(peso), B::Bo(cursiva), B::T(f.into()), B::T(nombre), B::I(b.len() as i64), B::T(STANDARD.encode(&b)), B::T(u.nombre)],
    )
    .await?;
    Ok(Json(lista(&st, &id).await?))
}

pub(super) async fn quitar(State(st): State<AppState>, o: Opcional, Path((id, fid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    exigir(&st, &o, &id).await?;
    exec(&st.pool, r#"UPDATE "ProyectoFuente" SET oculta = true WHERE id = $1 AND "solucionId" = $2"#, &[B::T(fid), B::T(id.clone())]).await?;
    Ok(Json(lista(&st, &id).await?))
}

/// Sin sesión: la pide el navegador de quien abre la demo.
pub(super) async fn publica(State(st): State<AppState>, Path(archivo): Path<String>) -> ApiResult<Response> {
    let (id, ext) = archivo.split_once('.').ok_or_else(|| no_encontrado("Tipografía"))?;
    let b = fetch_text_opt(&st.pool, r#"SELECT encode(datos, 'base64') FROM "ProyectoFuente" WHERE id = $1 AND formato = $2"#, &[B::T(id.into()), B::T(ext.into())]).await?.ok_or_else(|| no_encontrado("Tipografía"))?;
    let b = STANDARD.decode(b.replace('\n', "")).map_err(|_| ApiError::internal("No se pudo leer la tipografía"))?;
    let cab = [
        (header::CONTENT_TYPE, format!("font/{ext}")),
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".into()),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable".into()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
    ];
    Ok((cab, b).into_response())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_entran_tipografias() {
        assert_eq!([&b"wOF2xx"[..], b"wOFFxx", b"OTTOxx", &[0, 1, 0, 0, 9]].map(formato), [Some("woff2"), Some("woff"), Some("otf"), Some("ttf")]);
        assert!(formato(b"<svg onload").is_none() && formato(b"ttcf11").is_none() && formato(b"a").is_none());
    }

    #[test]
    fn nombre_y_grosor_no_pueden_romper_el_css() {
        assert!(familia_ok("Gotham Rounded-2") && familia_ok("Señal"));
        assert!(!familia_ok("") && !familia_ok("x';}body{") && !familia_ok("a</style>"));
        assert!(peso_ok("400") && peso_ok("100 900"));
        assert!(!peso_ok("") && !peso_ok("900 100") && !peso_ok("400;") && !peso_ok("0") && !peso_ok("1 2 3"));
    }
}
