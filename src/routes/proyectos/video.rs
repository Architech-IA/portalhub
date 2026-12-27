//! Lado público del video de la demo: pedirlo con sus opciones, ver las versiones, cambiar los textos y descargarlo.

use axum::{
    body::Body,
    http::{header, HeaderMap},
    response::Response,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::*;
use crate::motor::video_demo as vd;

/// Un video sin noticias en este tiempo se da por interrumpido (p. ej. si el servicio se reinició a mitad).
const VIVO: &str = "INTERVAL '7 minutes'";

async fn leer(st: &AppState, id: &str) -> ApiResult<Value> {
    Ok(fetch_json(
        &st.pool,
        &format!(
            r#"SELECT jsonb_build_object('demoLista', COALESCE((SELECT "demoStatus" = 'LIVE' OR "deployStatus" = 'LIVE' FROM "Solucion" WHERE id = $1), false),
                 'videos', COALESCE((SELECT jsonb_agg(to_jsonb(x) ORDER BY x.numero DESC) FROM (
                     SELECT id, numero, CASE WHEN estado IN ('EN_COLA', 'GENERANDO') AND "updatedAt" < NOW() - {VIVO} THEN 'ERROR' ELSE estado END AS estado,
                            progreso, error, parametros, guion, bytes, "creadoPorNombre", "createdAt" FROM "VideoDemo" WHERE "solucionId" = $1 ORDER BY numero DESC LIMIT 20) x), '[]'::jsonb))"#
        ),
        &[B::T(id.into())],
    )
    .await?)
}

pub(super) async fn listar(State(st): State<AppState>, o: Opcional, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    usuario(&o)?;
    Ok(Json(leer(&st, &id).await?))
}

/// Sin `desde`: recorre la demo y crea un video nuevo. Con `desde`: rearma ese video con otros textos u opciones, sin volver a grabar.
pub(super) async fn crear(State(st): State<AppState>, o: Opcional, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    let u = usuario(&o)?;
    if !super::ia::puede_escribir(&st, &id, &u.id).await {
        return Err(ApiError::forbidden("En este proyecto solo la persona asignada o un administrador puede crear el video"));
    }
    let p = vd::normalizar_parametros(&b);
    let desde = b["desde"].as_str().map(String::from);
    let guion = match &desde {
        None => None,
        Some(d) => {
            let g = fetch_json_opt(&st.pool, r#"SELECT guion FROM "VideoDemo" WHERE id = $1 AND "solucionId" = $2 AND guion IS NOT NULL"#, &[B::T(d.clone()), B::T(id.clone())])
                .await?
                .ok_or_else(|| ApiError::bad_request("Ese video no tiene guion para reutilizar"))?;
            let mut g = vd::cambiar_textos(&g, &b["textos"]);
            vd::aplicar_parametros(&mut g, &p);
            Some(g)
        }
    };
    let vid = new_id();
    let puesto = exec(
        &st.pool,
        &format!(
            r#"INSERT INTO "VideoDemo" (id, "solucionId", numero, parametros, guion, desde, "creadoPorId", "creadoPorNombre")
               SELECT $1, $2, COALESCE((SELECT MAX(numero) FROM "VideoDemo" WHERE "solucionId" = $2), 0) + 1, $3, NULLIF($4, 'null'::jsonb), $5, $6, $7
                WHERE NOT EXISTS (SELECT 1 FROM "VideoDemo" WHERE "solucionId" = $2 AND estado IN ('EN_COLA', 'GENERANDO') AND "updatedAt" > NOW() - {VIVO})"#
        ),
        &[B::T(vid.clone()), B::T(id.clone()), B::J(p), B::J(guion.unwrap_or(Value::Null)), B::OT(desde), B::T(u.id.clone()), B::T(u.nombre.clone())],
    )
    .await?;
    if puesto == 0 {
        return Err(ApiError::bad_request("Ya se está creando un video de esta demo: espera a que termine"));
    }
    if let Err(e) = crate::routes::motor::llamar_t(&st, "/api/video", json!({ "id": vid }), 30).await {
        exec(&st.pool, r#"UPDATE "VideoDemo" SET estado = 'ERROR', error = $2 WHERE id = $1"#, &[B::T(vid), B::T(e.to_string())]).await?;
        return Err(ApiError::bad_request(e));
    }
    Ok(Json(leer(&st, &id).await?))
}

/// Tramo pedido en `Range: bytes=a-b` (los navegadores lo necesitan para adelantar el video).
fn tramo(h: Option<&str>, total: u64) -> Option<(u64, u64)> {
    let (a, b) = h?.strip_prefix("bytes=")?.split_once('-')?;
    let (a, b) = match (a.parse::<u64>().ok(), b.parse::<u64>().ok()) {
        (Some(a), b) => (a, b.unwrap_or(total.saturating_sub(1)).min(total.saturating_sub(1))),
        (None, Some(n)) => (total.saturating_sub(n), total.saturating_sub(1)),
        _ => return None,
    };
    (a <= b && a < total).then_some((a, b.min(a + 4 * 1024 * 1024 - 1)))
}

pub(super) async fn archivo(State(st): State<AppState>, o: Opcional, Path((id, vid, cual)): Path<(String, String, String)>, Query(q): Query<HashMap<String, String>>, h: HeaderMap) -> ApiResult<Response> {
    usuario(&o)?;
    let (nombre, tipo) = match cual.as_str() {
        "video" => ("video.mp4", "video/mp4"),
        "portada" => ("portada.jpg", "image/jpeg"),
        _ => return Err(ApiError::not_found("Archivo desconocido")),
    };
    // La ruta se arma con el id que está en la base, nunca con texto libre de la dirección
    let f = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('id', v.id, 'numero', v.numero, 'nombre', s.nombre) FROM "VideoDemo" v JOIN "Solucion" s ON s.id = v."solucionId" WHERE v.id = $1 AND v."solucionId" = $2 AND v.estado = 'LISTO'"#, &[B::T(vid), B::T(id)])
        .await?
        .ok_or_else(|| ApiError::not_found("Ese video no existe"))?;
    let mut a = tokio::fs::File::open(vd::carpeta(f["id"].as_str().unwrap_or("-")).join(nombre)).await.map_err(|_| ApiError::not_found("El archivo ya no está"))?;
    let total = a.metadata().await.map_err(|e| ApiError::internal(e.to_string()))?.len();
    let rango = tramo(h.get(header::RANGE).and_then(|x| x.to_str().ok()), total);
    let (desde, hasta) = rango.unwrap_or((0, total.saturating_sub(1)));
    a.seek(std::io::SeekFrom::Start(desde)).await.map_err(|e| ApiError::internal(e.to_string()))?;
    let mut datos = Vec::new();
    a.take(hasta + 1 - desde).read_to_end(&mut datos).await.map_err(|e| ApiError::internal(e.to_string()))?;
    let mut r = Response::builder().header(header::CONTENT_TYPE, tipo).header(header::ACCEPT_RANGES, "bytes").header(header::CACHE_CONTROL, "private, max-age=3600").header(header::CONTENT_LENGTH, datos.len());
    if rango.is_some() {
        r = r.status(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {desde}-{hasta}/{total}"));
    }
    if q.contains_key("descargar") {
        let n: String = f["nombre"].as_str().unwrap_or("demo").chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let n = n.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-");
        r = r.header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"Video-{n}-v{}.mp4\"", f["numero"]));
    }
    r.body(Body::from(datos)).map_err(|e| ApiError::internal(e.to_string()))
}

#[cfg(test)]
mod pruebas {
    use super::tramo;

    #[test]
    fn el_rango_se_lee_bien() {
        assert_eq!(tramo(Some("bytes=0-"), 100), Some((0, 99)));
        assert_eq!(tramo(Some("bytes=10-19"), 100), Some((10, 19)));
        assert_eq!(tramo(Some("bytes=-5"), 100), Some((95, 99)));
        assert_eq!(tramo(Some("bytes=100-"), 100), None);
        assert_eq!(tramo(None, 100), None);
    }
}
