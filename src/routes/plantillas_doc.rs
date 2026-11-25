//! Catálogo de plantillas de documento (por tipo). Cada plantilla trae una estructura en Markdown que la IA debe respetar al redactar
//! y con la que arranca un documento vacío. Un entregable de tipo documento apunta a una plantilla por su id (`plantillaDoc`).
//! Cualquier persona con sesión puede leer el catálogo; solo un administrador crea, edita o archiva plantillas.
//! Variables que se llenan solas al abrir un documento: {{proyecto}} y {{fecha}}.

use axum::{
    extract::{Path, State},
    routing::{get, patch},
    Json, Router,
};
use serde_json::{json, Value};

use crate::{
    error::{ApiError, ApiResult},
    session::Session,
    state::AppState,
    util::{exec, fetch_json, fetch_json_opt, fetch_text_opt, new_id, B},
};

const TIPOS: [&str; 5] = ["acta", "briefing", "propuesta", "informe", "otro"];
const MESES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/plantillas-documento", get(listar).post(crear))
        .route("/api/plantillas-documento/{id}", patch(editar))
}

fn exigir_admin(se: &Session) -> Result<String, ApiError> {
    if se.is_admin() || se.is_service {
        Ok(if se.name.is_empty() { se.email.clone() } else { se.name.clone() })
    } else {
        Err(ApiError::forbidden("Solo un administrador puede editar las plantillas de documento"))
    }
}

/// Texto opcional dentro de un rango de largo: `None` si no viene; error si viene fuera de rango.
fn texto_opt(v: &Value, min: usize, max: usize, que: &str) -> Result<Option<String>, ApiError> {
    match v.as_str() {
        None if v.is_null() => Ok(None),
        None => Err(ApiError::bad_request(format!("{que}: debe ser texto"))),
        Some(s) => {
            let s = s.trim();
            let n = s.chars().count();
            if n < min || n > max {
                Err(ApiError::bad_request(format!("{que}: debe tener entre {min} y {max} caracteres")))
            } else {
                Ok(Some(s.to_string()))
            }
        }
    }
}

fn tipo_opt(v: &Value) -> Result<Option<String>, ApiError> {
    match v.as_str() {
        None => Ok(None),
        Some(t) if TIPOS.contains(&t) => Ok(Some(t.to_string())),
        Some(_) => Err(ApiError::bad_request(format!("tipo: debe ser uno de {}", TIPOS.join(", ")))),
    }
}

async fn listar(State(st): State<AppState>, _se: Session) -> ApiResult<Json<Value>> {
    let v = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(to_jsonb(t) ORDER BY t.estado, t.tipo, t.nombre), '[]'::jsonb) FROM (
             SELECT id, nombre, tipo, descripcion, estructura, marca, version, estado, "actualizadoPor", "updatedAt" FROM "PlantillaDocumento") t"#,
        &[],
    )
    .await?;
    Ok(Json(json!({ "plantillas": v, "tipos": TIPOS })))
}

async fn crear(State(st): State<AppState>, se: Session, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    let quien = exigir_admin(&se)?;
    let nombre = texto_opt(&b["nombre"], 3, 120, "nombre")?.ok_or_else(|| ApiError::bad_request("Falta el nombre"))?;
    let tipo = tipo_opt(&b["tipo"])?.unwrap_or_else(|| "otro".into());
    let descripcion = texto_opt(&b["descripcion"], 0, 300, "descripción")?.filter(|d| !d.is_empty());
    let estructura = texto_opt(&b["estructura"], 1, 6000, "estructura")?.ok_or_else(|| ApiError::bad_request("Falta la estructura"))?;
    let marca = b["marca"].as_bool().unwrap_or(true);
    let id = new_id();
    exec(
        &st.pool,
        r#"INSERT INTO "PlantillaDocumento" (id, nombre, tipo, descripcion, estructura, marca, "actualizadoPor") VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        &[B::T(id.clone()), B::T(nombre), B::T(tipo), B::OT(descripcion), B::T(estructura), B::Bo(marca), B::T(quien)],
    )
    .await?;
    Ok(Json(json!({ "id": id })))
}

/// Edita o archiva una plantilla. Si cambia la estructura, sube la versión. Los documentos ya escritos no cambian.
async fn editar(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    let quien = exigir_admin(&se)?;
    let actual = fetch_json_opt(&st.pool, r#"SELECT to_jsonb(p) FROM "PlantillaDocumento" p WHERE id = $1"#, &[B::T(id.clone())])
        .await?
        .ok_or_else(|| ApiError::not_found("Esa plantilla no existe"))?;
    let nombre = texto_opt(&b["nombre"], 3, 120, "nombre")?.unwrap_or_else(|| actual["nombre"].as_str().unwrap_or_default().to_string());
    let tipo = tipo_opt(&b["tipo"])?.unwrap_or_else(|| actual["tipo"].as_str().unwrap_or("otro").to_string());
    let descripcion = match texto_opt(&b["descripcion"], 0, 300, "descripción")? {
        Some(d) => Some(d).filter(|d| !d.is_empty()),
        None => actual["descripcion"].as_str().map(str::to_string),
    };
    let estructura_vieja = actual["estructura"].as_str().unwrap_or_default().to_string();
    let estructura = texto_opt(&b["estructura"], 1, 6000, "estructura")?.unwrap_or_else(|| estructura_vieja.clone());
    let marca = b["marca"].as_bool().unwrap_or_else(|| actual["marca"].as_bool().unwrap_or(true));
    let estado = match b["estado"].as_str() {
        None => actual["estado"].as_str().unwrap_or("ACTIVA").to_string(),
        Some(e @ ("ACTIVA" | "ARCHIVADA")) => e.to_string(),
        Some(_) => return Err(ApiError::bad_request("estado: debe ser ACTIVA o ARCHIVADA")),
    };
    let version = actual["version"].as_i64().unwrap_or(1) + if estructura != estructura_vieja { 1 } else { 0 };
    exec(
        &st.pool,
        r#"UPDATE "PlantillaDocumento" SET nombre = $2, tipo = $3, descripcion = $4, estructura = $5, marca = $6, version = $7, estado = $8, "actualizadoPor" = $9, "updatedAt" = NOW() WHERE id = $1"#,
        &[B::T(id.clone()), B::T(nombre), B::T(tipo), B::OT(descripcion), B::T(estructura), B::Bo(marca), B::I(version), B::T(estado), B::T(quien)],
    )
    .await?;
    Ok(Json(json!({ "id": id, "version": version })))
}

/// Estructura y versión de una plantilla del catálogo (para armar el documento de un entregable).
pub async fn estructura_de(st: &AppState, id: &str) -> Option<(String, i64)> {
    let v = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('e', estructura, 'v', version) FROM "PlantillaDocumento" WHERE id = $1"#, &[B::T(id.into())])
        .await
        .ok()??;
    Some((v["e"].as_str()?.to_string(), v["v"].as_i64().unwrap_or(1)))
}

/// Llena las variables de la plantilla con lo que ya sabe el proyecto.
pub fn sustituir(texto: &str, proyecto: &str, fecha: &str) -> String {
    texto.replace("{{proyecto}}", proyecto).replace("{{fecha}}", fecha)
}

/// La fecha de hoy en Colombia, escrita («24 de noviembre de 2026»).
pub async fn hoy_texto(st: &AppState) -> String {
    let iso = fetch_text_opt(&st.pool, "SELECT to_char(NOW() AT TIME ZONE 'America/Bogota', 'YYYY-MM-DD')", &[]).await.ok().flatten().unwrap_or_default();
    let p: Vec<&str> = iso.split('-').collect();
    match (p.first(), p.get(1).and_then(|m| m.parse::<usize>().ok()), p.get(2)) {
        (Some(a), Some(m), Some(d)) if (1..=12).contains(&m) => format!("{} de {} de {}", d.trim_start_matches('0'), MESES[m - 1], a),
        _ => iso,
    }
}
