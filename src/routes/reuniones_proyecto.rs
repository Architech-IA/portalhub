//! Reuniones del calendario asociadas a un proyecto (vínculo muchos a muchos, con fase opcional).
//! Las sugeridas salen de coincidencias de nombre (solución, cliente) en título o asistentes y siempre las confirma una persona.

use axum::{
    extract::{Path, State},
    routing::{delete, get},
    Json, Router,
};
use serde_json::{json, Value};

use crate::{
    error::{ApiError, ApiResult},
    routes::{fuentes::puede_ver_reunion, solucion_hub::nombre_de},
    session::Session,
    state::AppState,
    util::{exec, fetch_json, fetch_json_opt, B},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/proyectos/{id}/reuniones", get(listar).post(vincular))
        .route("/api/proyectos/{id}/reuniones/{mid}", delete(desvincular))
}

const PALABRAS_VACIAS: [&str; 14] = ["para", "como", "sesión", "sesion", "reunión", "reunion", "plataforma", "gestión", "gestion", "proyecto", "sas", "ltda", "del", "los"];

/// Palabras distintivas de un nombre (≥4 letras, sin genéricas).
pub(crate) fn claves(nombre: &str) -> Vec<String> {
    nombre
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| p.chars().count() >= 4 && !PALABRAS_VACIAS.contains(p))
        .map(String::from)
        .collect()
}

/// ¿Por qué esta reunión parece de este proyecto? Devuelve el motivo si el nombre completo o al menos dos palabras distintivas coinciden.
pub(crate) fn motivo(nombres: &[(&str, &str)], titulo: &str, asistentes: &str) -> Option<String> {
    let t = titulo.to_lowercase();
    let a = asistentes.to_lowercase();
    for (rotulo, n) in nombres {
        let n = n.trim().to_lowercase();
        if n.chars().count() >= 4 && t.contains(&n) {
            return Some(format!("El título menciona «{rotulo}»"));
        }
        let ks = claves(&n);
        let hit = ks.iter().filter(|k| t.contains(k.as_str()) || a.contains(k.as_str())).count();
        if ks.len() >= 2 && hit >= 2 {
            return Some(format!("Coincide con «{rotulo}» en título o asistentes"));
        }
    }
    None
}

async fn listar(State(st): State<AppState>, sesion: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    sesion.require_user()?;
    let p = fetch_json_opt(
        &st.pool,
        r#"SELECT jsonb_build_object('nombre', s.nombre, 'cliente', c.nombre, 'razon', c."razonSocial", 'email', c.email)
           FROM "Solucion" s LEFT JOIN "ProyectoFicha" f ON f."solucionId" = s.id LEFT JOIN "Cliente" c ON c.id = f."clienteId" WHERE s.id = $1"#,
        &[B::T(id.clone())],
    )
    .await?
    .ok_or_else(|| ApiError::not_found("Proyecto no encontrado"))?;
    let filas = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('id', m.id, 'titulo', m.title, 'fecha', m.date, 'tipo', m.type, 'userId', m."userId", 'attendees', m.attendees,
             'conContenido', (length(COALESCE(m.hub, '')) > 20 OR length(COALESCE(m.notes, '')) > 0 OR m."actaFile" IS NOT NULL),
             'vinculada', (r."meetingId" IS NOT NULL), 'faseClave', r."faseClave", 'nota', r.nota, 'vinculadoPor', r."creadoPor",
             'importada', EXISTS (SELECT 1 FROM "FuenteProyecto" fp WHERE fp."solucionId" = $1 AND fp.origen = 'reunion:' || m.id)) ORDER BY m.date DESC), '[]'::jsonb)
           FROM (SELECT * FROM "Meeting" ORDER BY date DESC LIMIT 150) m LEFT JOIN "ReunionSolucion" r ON r."meetingId" = m.id AND r."solucionId" = $1"#,
        &[B::T(id)],
    )
    .await?;
    let nombre = p["nombre"].as_str().unwrap_or("");
    let cliente = p["cliente"].as_str().unwrap_or("");
    let razon = p["razon"].as_str().unwrap_or("");
    let dominio = p["email"].as_str().and_then(|e| e.split('@').nth(1)).unwrap_or("");
    let mut nombres: Vec<(&str, &str)> = vec![("la solución", nombre), ("el cliente", cliente), ("la razón social", razon)];
    nombres.retain(|(_, n)| !n.is_empty());
    let genericos = ["gmail.com", "hotmail.com", "outlook.com", "yahoo.com"];
    let (mut vinculadas, mut sugeridas, mut otras) = (vec![], vec![], vec![]);
    for m in filas.as_array().cloned().unwrap_or_default() {
        if !puede_ver_reunion(&sesion, &m) {
            continue;
        }
        if m["vinculada"].as_bool() == Some(true) {
            vinculadas.push(json!({ "id": m["id"], "titulo": m["titulo"], "fecha": m["fecha"], "tipo": m["tipo"], "conContenido": m["conContenido"], "faseClave": m["faseClave"], "nota": m["nota"], "asistentes": m["attendees"], "vinculadoPor": m["vinculadoPor"], "importada": m["importada"] }));
            continue;
        }
        let asist = m["attendees"].as_str().unwrap_or("");
        let por_dominio = !dominio.is_empty() && !genericos.contains(&dominio) && asist.to_lowercase().contains(&format!("@{}", dominio.to_lowercase()));
        let why = motivo(&nombres, m["titulo"].as_str().unwrap_or(""), asist).or_else(|| if por_dominio { Some(format!("Hay asistentes de @{dominio}")) } else { None });
        let resumen = json!({ "id": m["id"], "titulo": m["titulo"], "fecha": m["fecha"], "tipo": m["tipo"], "conContenido": m["conContenido"], "asistentes": m["attendees"] });
        match why {
            Some(w) => sugeridas.push(json!({ "id": m["id"], "titulo": m["titulo"], "fecha": m["fecha"], "tipo": m["tipo"], "conContenido": m["conContenido"], "motivo": w, "asistentes": m["attendees"] })),
            None => {
                if otras.len() < 150 {
                    otras.push(resumen)
                }
            }
        }
    }
    Ok(Json(json!({ "vinculadas": vinculadas, "sugeridas": sugeridas, "otras": otras })))
}

async fn vincular(State(st): State<AppState>, sesion: Session, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Json<Value>> {
    sesion.require_user()?;
    let mid = b["meetingId"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| ApiError::bad_request("meetingId requerido"))?.to_string();
    let m = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('userId', "userId", 'attendees', attendees) FROM "Meeting" WHERE id = $1"#, &[B::T(mid.clone())])
        .await?
        .ok_or_else(|| ApiError::not_found("Reunión no encontrada"))?;
    if !puede_ver_reunion(&sesion, &m) {
        return Err(ApiError::forbidden("No participas en esa reunión"));
    }
    let fase = b["faseClave"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(60).collect::<String>());
    let nota = b["nota"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(500).collect::<String>());
    let origen = if b["sugerida"].as_bool() == Some(true) { "SUGERIDA" } else { "MANUAL" };
    exec(
        &st.pool,
        r#"INSERT INTO "ReunionSolucion" ("meetingId", "solucionId", "faseClave", nota, origen, "creadoPor") VALUES ($1, $2, $3, $4, $5, $6)
           ON CONFLICT ("meetingId", "solucionId") DO UPDATE SET "faseClave" = EXCLUDED."faseClave", nota = EXCLUDED.nota"#,
        &[B::T(mid), B::T(id), B::OT(fase), B::OT(nota), B::T(origen.into()), B::T(nombre_de(&sesion))],
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn desvincular(State(st): State<AppState>, sesion: Session, Path((id, mid)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    sesion.require_user()?;
    exec(&st.pool, r#"DELETE FROM "ReunionSolucion" WHERE "meetingId" = $1 AND "solucionId" = $2"#, &[B::T(mid), B::T(id)]).await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sugiere_por_nombre_del_cliente() {
        assert!(motivo(&[("el cliente", "La Promotora Seguros")], "Sesión de Descubrimiento - La Promotora Seguros", "").is_some());
        assert!(motivo(&[("el cliente", "La Promotora Seguros")], "Daily interno", "equipo@architechia.co").is_none());
    }

    #[test]
    fn dos_palabras_distintivas_bastan() {
        assert!(motivo(&[("la solución", "Plataforma Gestión Operativa Promotora")], "Revisión Operativa de la Promotora", "").is_some());
        assert!(motivo(&[("la solución", "Plataforma Gestión Operativa Promotora")], "Revisión de Promotora", "").is_none());
    }
}
