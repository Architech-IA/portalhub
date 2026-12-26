//! Cambios que se propagan: cuando un artefacto cambia, queda registrado (quién, de qué versión a cuál, a qué afecta) y lo que
//! dependía de él pasa a «por revisar» hasta que una persona lo cierra. Nada se reescribe solo.
//!
//! El cambio se detecta comparando la versión actual de cada artefacto con la última vista (`ArtefactoVista`), así que da igual por
//! dónde se haya editado. `sincronizar` se llama tras cada escritura, al abrir el proyecto y al arrancar (línea base).

use std::collections::{HashMap, HashSet, VecDeque};

use axum::{
    extract::{Path, Query, State},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};

use crate::{
    error::{ApiError, ApiResult},
    routes::{artefactos, catalogo_artefactos, solucion_hub::{nombre_de, parse_o_texto}},
    session::Session,
    state::AppState,
    util::{exec, fetch_json, fetch_json_opt, fetch_text_opt, new_id, s_o_nulo, B},
};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/proyectos/{id}/impactos", get(listar))
        .route("/api/proyectos/{id}/impactos/previo", get(previo))
        .route("/api/revisiones-cambio/{rid}/cerrar", post(cerrar))
}

// ═══════════════════════════ Lógica pura (con pruebas) ═══════════════════════════
/// Lo primero que existe río abajo de `origen`: los dependientes directos con contenido; si uno aún no existe, se mira a través de él.
/// `requisitos` es una vista del PRD (no un documento aparte): solo se atraviesa si los requisitos cambiaron de verdad.
pub(crate) fn afectados_directos(filas: &[Value], origen: &str, cambiaron_requisitos: bool) -> Vec<String> {
    let mut vistos: HashSet<String> = HashSet::from([origen.to_string()]);
    let mut cola = VecDeque::from([origen.to_string()]);
    let mut out = vec![];
    while let Some(actual) = cola.pop_front() {
        for t in filas {
            let clave = t["clave"].as_str().unwrap_or("");
            let depende = t["entradas"].as_array().map(|a| a.iter().any(|e| e == actual.as_str())).unwrap_or(false);
            if !depende || vistos.contains(clave) || (clave == "requisitos" && !cambiaron_requisitos) {
                continue;
            }
            vistos.insert(clave.to_string());
            // Incidentes, solicitudes, decisiones y fuentes son registros de lo que pasó: no se «ponen al día».
            if matches!(t["fuente"]["tipo"].as_str(), Some("casos" | "decisiones" | "fuentes")) {
                continue;
            }
            if clave == "requisitos" || t["instancia"]["existe"] != true {
                cola.push_back(clave.to_string());
            } else {
                out.push(clave.to_string());
            }
        }
    }
    out
}

/// Qué código ya publicado pudo quedar atrás: (ref, título, fase).
pub(crate) fn codigo_afectado(origen: &str, demo_viva: bool, produccion_viva: bool) -> Vec<(&'static str, &'static str, Option<&'static str>)> {
    let mut out = vec![];
    if demo_viva && matches!(origen, "spec_demo" | "arquitectura" | "disenoTecnico") {
        out.push(("demo", "Código de la demo publicada", Some("demo")));
    }
    if produccion_viva && matches!(origen, "prd" | "arquitectura" | "disenoTecnico") {
        out.push(("produccion", "Código en producción", None));
    }
    out
}

// ═══════════════════════════ Impacto ═══════════════════════════
fn item(tipo: &str, r: &str, titulo: &str, fase: Value) -> Value {
    json!({ "tipo": tipo, "ref": r, "titulo": titulo, "fase": fase })
}

/// Todo lo que hay que revisar si `clave` cambia. `requisitos` son los (id, texto, motivo) que cambian, si el artefacto es el PRD.
async fn calcular_afectados(st: &AppState, id: &str, filas: &[Value], clave: &str, requisitos: &[(String, String, &'static str)]) -> Result<Vec<Value>, ApiError> {
    let mut out = vec![];
    let (mut tareas, mut pruebas) = (vec![], vec![]);
    if !requisitos.is_empty() {
        let ids = json!(requisitos.iter().map(|r| r.0.clone()).collect::<Vec<_>>()).to_string();
        let t = fetch_json(&st.pool, r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 't', concat_ws(' — ', "taskCode", title))), '[]'::jsonb) FROM "BacklogItem" WHERE "solucionId" = $1 AND status::text <> 'CANCELLED' AND "prdRequisitoId" IN (SELECT jsonb_array_elements_text($2::text::jsonb))"#, &[B::T(id.into()), B::T(ids.clone())]).await?;
        tareas = t.as_array().cloned().unwrap_or_default();
        let p = fetch_json(&st.pool, r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 't', concat_ws(' — ', "reqCodigo", titulo))), '[]'::jsonb) FROM "PruebaAceptacion" WHERE "solucionId" = $1 AND "reqId" IN (SELECT jsonb_array_elements_text($2::text::jsonb))"#, &[B::T(id.into()), B::T(ids)]).await?;
        pruebas = p.as_array().cloned().unwrap_or_default();
    }
    for c in afectados_directos(filas, clave, !requisitos.is_empty()) {
        if c == "pruebas_aceptacion" && !pruebas.is_empty() {
            continue; // van una por una
        }
        if let Some(f) = filas.iter().find(|t| t["clave"] == c.as_str()) {
            out.push(item("ARTEFACTO", &c, f["nombre"].as_str().unwrap_or(&c), f["faseDuena"].clone()));
        }
    }
    for t in &tareas {
        out.push(item("TAREA", t["id"].as_str().unwrap_or(""), t["t"].as_str().unwrap_or(""), Value::Null));
    }
    for p in &pruebas {
        out.push(item("PRUEBA", p["id"].as_str().unwrap_or(""), p["t"].as_str().unwrap_or(""), Value::Null));
    }
    let v = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('demo', COALESCE("demoStatus" = 'LIVE', false), 'prod', COALESCE("deployStatus" = 'LIVE', false)) FROM "Solucion" WHERE id = $1"#, &[B::T(id.into())]).await?.unwrap_or(Value::Null);
    for (r, titulo, fase) in codigo_afectado(clave, v["demo"] == true, v["prod"] == true) {
        out.push(item("CODIGO", r, titulo, json!(fase)));
    }
    Ok(out)
}

/// Requisitos que cambiaron en la última edición del PRD. `SolucionPrdVersion` guarda lo que había ANTES de cada edición,
/// así que se compara la última guardada con el PRD vigente.
pub(super) async fn requisitos_del_ultimo_cambio(st: &AppState, id: &str) -> Result<Vec<(String, String, &'static str)>, ApiError> {
    let Some(antes) = fetch_text_opt(&st.pool, r#"SELECT contenido FROM "SolucionPrdVersion" WHERE "solucionId" = $1 ORDER BY version DESC LIMIT 1"#, &[B::T(id.into())]).await? else { return Ok(vec![]) };
    let ahora = fetch_text_opt(&st.pool, r#"SELECT prd FROM "Solucion" WHERE id = $1"#, &[B::T(id.into())]).await?.unwrap_or_default();
    Ok(super::requisitos_cambiados(&parse_o_texto(&antes), &parse_o_texto(&ahora)))
}

// ═══════════════════════════ Detección ═══════════════════════════
/// Registra los cambios ocurridos desde la última vez y deja «por revisar» lo que dependía de ellos. La primera vez solo fija la línea base.
pub(crate) async fn sincronizar(st: &AppState, id: &str, quien: Option<&str>) -> Result<(), ApiError> {
    let v = fetch_json(&st.pool, r#"SELECT COALESCE(jsonb_object_agg(clave, version), '{}'::jsonb) FROM "ArtefactoVista" WHERE "solucionId" = $1"#, &[B::T(id.into())]).await?;
    let vistas: HashMap<String, i64> = v.as_object().map(|o| o.iter().filter_map(|(k, n)| Some((k.clone(), n.as_i64()?))).collect()).unwrap_or_default();
    if vistas.is_empty() {
        // Los artefactos formados por varios documentos ahora cuentan la suma de sus versiones: su línea base anterior ya no es comparable.
        exec(&st.pool, r#"DELETE FROM "ArtefactoDerivacion" d USING "ArtefactoTipo" t WHERE d."solucionId" = $1 AND t.clave = d."claveOrigen" AND t.fuente->>'tipo' = 'documento_fase' AND jsonb_array_length(t."entregableClaves") > 1"#, &[B::T(id.into())]).await?;
    }
    let (filas, _) = catalogo_artefactos::filas(st, id).await?;
    let mut nuevos = 0usize;
    let mut nombres = vec![];
    for f in &filas {
        let clave = f["clave"].as_str().unwrap_or("");
        let Some(actual) = catalogo_artefactos::revision_de(&f["instancia"]).filter(|_| f["instancia"]["existe"] == true && clave != "requisitos") else { continue };
        let Some(&antes) = vistas.get(clave) else {
            exec(&st.pool, r#"INSERT INTO "ArtefactoVista" ("solucionId", clave, version) VALUES ($1, $2, $3::int) ON CONFLICT DO NOTHING"#, &[B::T(id.into()), B::T(clave.into()), B::I(actual)]).await?;
            continue;
        };
        if actual == antes {
            continue;
        }
        // Solo quien logra mover la marca registra el cambio: dos llamadas a la vez no lo duplican.
        let mio = exec(&st.pool, r#"UPDATE "ArtefactoVista" SET version = $3::int, "updatedAt" = NOW() WHERE "solucionId" = $1 AND clave = $2 AND version = $4::int"#, &[B::T(id.into()), B::T(clave.into()), B::I(actual), B::I(antes)]).await?;
        if mio == 0 || actual < antes {
            continue;
        }
        let nombre = f["nombre"].as_str().unwrap_or(clave);
        let reqs = if clave == "prd" { requisitos_del_ultimo_cambio(st, id).await? } else { vec![] };
        let afectados = calcular_afectados(st, id, &filas, clave, &reqs).await?;
        let autor = match quien {
            Some(q) => Some(q.to_string()),
            None => fetch_text_opt(&st.pool, r#"SELECT "actualizadoPor" FROM "ProyectoDocumento" WHERE "solucionId" = $1 AND "entregableClave" IN (SELECT jsonb_array_elements_text($2::text::jsonb)) ORDER BY "updatedAt" DESC LIMIT 1"#, &[B::T(id.into()), B::T(f["entregableClaves"].to_string())]).await?,
        };
        let cid = new_id();
        let impacto = json!({ "afectados": afectados, "requisitos": reqs.iter().map(|r| json!({ "id": r.0, "texto": r.1, "motivo": r.2 })).collect::<Vec<_>>() });
        exec(
            &st.pool,
            r#"INSERT INTO "ArtefactoCambio" (id, "solucionId", clave, nombre, "versionAntes", "versionDespues", "porNombre", impacto) VALUES ($1, $2, $3, $4, $5::int, $6::int, $7, $8)"#,
            &[B::T(cid.clone()), B::T(id.into()), B::T(clave.into()), B::T(nombre.into()), B::I(antes), B::I(actual), B::OT(autor.clone()), B::J(impacto)],
        )
        .await?;
        let motivo = format!("Cambió «{nombre}»{} después de que se hiciera esto.", autor.map(|a| format!(" ({a})")).unwrap_or_default());
        let mut de_este = 0;
        for a in &afectados {
            let t = |k: &str| a[k].as_str().unwrap_or("").to_string();
            let nueva = fetch_json_opt(
                &st.pool,
                r#"WITH x AS (INSERT INTO "RevisionPendiente" (id, "solucionId", "cambioId", origen, tipo, ref, titulo, fase, motivo) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                     ON CONFLICT ("solucionId", tipo, ref, origen) WHERE estado = 'PENDIENTE' DO UPDATE SET "cambioId" = EXCLUDED."cambioId", motivo = EXCLUDED.motivo, titulo = EXCLUDED.titulo, "actualizadoEn" = NOW()
                     RETURNING (xmax = 0) AS nueva) SELECT to_jsonb(nueva) FROM x"#,
                &[B::T(new_id()), B::T(id.into()), B::T(cid.clone()), B::T(clave.into()), B::T(t("tipo")), B::T(t("ref")), B::T(t("titulo")), B::OT(a["fase"].as_str().map(String::from)), B::T(motivo.clone())],
            )
            .await?;
            de_este += usize::from(nueva == Some(json!(true)));
        }
        if de_este > 0 {
            nuevos += de_este;
            nombres.push(format!("«{nombre}»"));
        }
    }
    if nuevos > 0 {
        // Solo avisa de lo nuevo: seguir editando el mismo documento no repite el aviso.
        crate::routes::fases::notificar_admins(st, id, "Hay trabajo por revisar", &format!("Cambió {}: {nuevos} cosa(s) que dependían de eso quedaron por revisar.", nombres.join(", "))).await;
    }
    Ok(())
}

/// Igual que `sincronizar`, sin hacer esperar a quien guardó.
pub(crate) fn sincronizar_despues(st: &AppState, id: &str, quien: &str) {
    let (st, id, quien) = (st.clone(), id.to_string(), quien.to_string());
    tokio::spawn(async move {
        if let Err(e) = sincronizar(&st, &id, Some(&quien)).await {
            tracing::error!("[cambios] {id}: {e:?}");
        }
    });
}

/// Al arrancar: línea base de todos los proyectos, para que el primer cambio ya se detecte aunque nadie haya abierto el Catálogo.
pub(crate) fn iniciar_linea_base(st: AppState) {
    tokio::spawn(async move {
        let ids = fetch_json(&st.pool, r#"SELECT COALESCE(jsonb_agg("solucionId"), '[]'::jsonb) FROM "ProyectoFase""#, &[]).await.unwrap_or(Value::Null);
        for id in ids.as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str()) {
            if let Err(e) = sincronizar(&st, id, None).await {
                tracing::error!("[cambios] línea base de {id}: {e:?}");
            }
        }
    });
}

/// Lo pendiente, en texto, para el contexto de la IA. No incluye lo de fases posteriores a la suya.
pub(crate) async fn para_contexto(st: &AppState, id: &str, posteriores: &[String]) -> Option<String> {
    let v = fetch_json(&st.pool, r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('t', titulo, 'm', motivo, 'f', fase) ORDER BY "createdAt"), '[]'::jsonb) FROM "RevisionPendiente" WHERE "solucionId" = $1 AND estado = 'PENDIENTE'"#, &[B::T(id.into())]).await.ok()?;
    let l: Vec<String> = v.as_array()?.iter()
        .filter(|x| x["f"].as_str().map(|f| !posteriores.iter().any(|p| p == f)).unwrap_or(true))
        .take(20)
        .map(|x| format!("- {}: {}", x["t"].as_str().unwrap_or(""), x["m"].as_str().unwrap_or("")))
        .collect();
    (!l.is_empty()).then(|| format!("## Por revisar: cambió algo de lo que dependen\n{}\nEsto puede estar desactualizado frente a su fuente: si lo usas, contrástalo con el documento que cambió, que es el que manda, y dilo. Puedes proponer el ajuste; quien lo da por revisado es una persona.", l.join("\n")))
}

/// Una persona marcó el artefacto como revisado (aquí o en el Catálogo): se cierran sus pendientes.
pub(crate) async fn cerrar_de_artefacto(st: &AppState, id: &str, clave: &str, quien: &str) -> Result<(), ApiError> {
    exec(&st.pool, r#"UPDATE "RevisionPendiente" SET estado = 'REVISADO', "revisadoPor" = $3, "revisadoEn" = NOW() WHERE "solucionId" = $1 AND tipo = 'ARTEFACTO' AND ref = $2 AND estado = 'PENDIENTE'"#, &[B::T(id.into()), B::T(clave.into()), B::T(quien.into())]).await?;
    Ok(())
}

/// ¿El documento es de una fase que el proyecto ya aprobó y dejó atrás?
pub(crate) async fn fase_cerrada(st: &AppState, id: &str, fase: &str) -> Result<bool, ApiError> {
    let Some(p) = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('actual', "faseActual", 'estado', estado, 'fases', definicion->'fases') FROM "ProyectoFase" WHERE "solucionId" = $1"#, &[B::T(id.into())]).await? else { return Ok(false) };
    let pos = |c: &str| p["fases"].as_array().and_then(|a| a.iter().position(|f| f["clave"] == c));
    Ok(match (pos(fase), p["actual"].as_str().and_then(pos)) {
        (Some(f), Some(a)) => f < a || p["estado"] == "COMPLETADO",
        _ => false,
    })
}

// ═══════════════════════════ Rutas ═══════════════════════════
fn exigir(sesion: &Session) -> Result<(), ApiError> {
    if !sesion.is_service {
        sesion.require_user()?;
    }
    Ok(())
}

async fn listar(State(st): State<AppState>, sesion: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    exigir(&sesion)?;
    sincronizar(&st, &id, None).await?;
    let pendientes = fetch_json(
        &st.pool,
        // `editadoDespues`: el artefacto ya se tocó tras el cambio; probablemente solo falta darlo por revisado.
        r#"SELECT COALESCE(jsonb_agg(to_jsonb(r) || jsonb_build_object('origenNombre', o.nombre, 'fuente', t.fuente->>'tipo', 'columna', t.fuente->>'columna', 'entregable',
                    (SELECT d."entregableClave" FROM "ProyectoDocumento" d WHERE d."solucionId" = r."solucionId" AND t.fuente->>'tipo' = 'documento_fase' AND t."entregableClaves" ? d."entregableClave" AND btrim(d.contenido) <> '' ORDER BY d."updatedAt" DESC LIMIT 1),
                    'editadoDespues', COALESCE(v."updatedAt" > r."actualizadoEn", false)) ORDER BY r."createdAt"), '[]'::jsonb)
             FROM "RevisionPendiente" r LEFT JOIN "ArtefactoTipo" o ON o.clave = r.origen
             LEFT JOIN "ArtefactoTipo" t ON r.tipo = 'ARTEFACTO' AND t.clave = r.ref
             LEFT JOIN "ArtefactoVista" v ON r.tipo = 'ARTEFACTO' AND v."solucionId" = r."solucionId" AND v.clave = r.ref
            WHERE r."solucionId" = $1 AND r.estado = 'PENDIENTE'"#,
        &[B::T(id.clone())],
    )
    .await?;
    let historial = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(to_jsonb(c) || jsonb_build_object('revisiones', (SELECT COALESCE(jsonb_agg(jsonb_build_object('titulo', r.titulo, 'estado', r.estado, 'por', r."revisadoPor", 'en', r."revisadoEn", 'nota', r.nota)), '[]'::jsonb) FROM "RevisionPendiente" r WHERE r."cambioId" = c.id)) ORDER BY c."createdAt" DESC), '[]'::jsonb)
             FROM (SELECT * FROM "ArtefactoCambio" WHERE "solucionId" = $1 ORDER BY "createdAt" DESC LIMIT 40) c"#,
        &[B::T(id)],
    )
    .await?;
    Ok(Json(json!({ "pendientes": pendientes, "historial": historial })))
}

/// A qué afectaría aceptar un cambio, antes de aceptarlo: `?propuesta=<id>` (artefacto del hub) o `?entregable=<clave>&fase=<clave>` (documento de fase).
async fn previo(State(st): State<AppState>, sesion: Session, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> ApiResult<Json<Value>> {
    exigir(&sesion)?;
    let (filas, _) = catalogo_artefactos::filas(&st, &id).await?;
    let mut reqs = vec![];
    let (fila, aprobado) = if let Some(pid) = q.get("propuesta") {
        let p = fetch_json_opt(&st.pool, r#"SELECT to_jsonb(p) FROM "ArtefactoPropuesta" p WHERE p.id = $1 AND p."solucionId" = $2"#, &[B::T(pid.clone()), B::T(id.clone())]).await?.ok_or_else(|| ApiError::not_found("Propuesta no encontrada"))?;
        let clave = p["clave"].as_str().unwrap_or("");
        if clave == "prd" {
            let actual = fetch_text_opt(&st.pool, r#"SELECT prd FROM "Solucion" WHERE id = $1"#, &[B::T(id.clone())]).await?.unwrap_or_default();
            if let Ok(nuevo) = artefactos::aplicar_ops(clave, &actual, &p["ops"]) {
                reqs = super::requisitos_cambiados(&parse_o_texto(&actual), &parse_o_texto(&nuevo));
            }
        }
        let f = filas.iter().find(|t| t["clave"] == clave);
        (f, f.map(|f| f["instancia"]["estado"] == "APROBADO").unwrap_or(false))
    } else {
        let e = q.get("entregable").map(String::as_str).unwrap_or("");
        let f = filas.iter().find(|t| t["entregableClaves"].as_array().map(|a| a.iter().any(|x| x == e)).unwrap_or(false));
        (f, match q.get("fase") { Some(fase) => fase_cerrada(&st, &id, fase).await?, None => false })
    };
    let Some(f) = fila else { return Ok(Json(json!({ "aprobado": aprobado, "afectados": [], "requisitos": [] }))) };
    let clave = f["clave"].as_str().unwrap_or("");
    let afectados = calcular_afectados(&st, &id, &filas, clave, &reqs).await?;
    Ok(Json(json!({
        "clave": clave, "nombre": f["nombre"], "aprobado": aprobado, "afectados": afectados,
        "requisitos": reqs.iter().map(|r| json!({ "id": r.0, "texto": r.1, "motivo": r.2 })).collect::<Vec<_>>(),
    })))
}

async fn cerrar(State(st): State<AppState>, sesion: Session, Path(rid): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    sesion.require_user()?; // lo da por revisado una persona, no la IA ni un servicio
    let quien = nombre_de(&sesion);
    let r = fetch_json_opt(
        &st.pool,
        r#"WITH up AS (UPDATE "RevisionPendiente" SET estado = 'REVISADO', "revisadoPor" = $2, "revisadoEn" = NOW(), nota = $3 WHERE id = $1 AND estado = 'PENDIENTE' RETURNING *) SELECT to_jsonb(up) FROM up"#,
        &[B::T(rid), B::T(quien.clone()), B::OT(s_o_nulo(&body, "nota").map(|n| n.chars().take(500).collect()))],
    )
    .await?
    .ok_or_else(|| ApiError::bad_request("Eso ya estaba revisado"))?;
    if r["tipo"] == "ARTEFACTO" {
        let (sol, clave) = (r["solucionId"].as_str().unwrap_or(""), r["ref"].as_str().unwrap_or(""));
        let quedan = fetch_text_opt(&st.pool, r#"SELECT id FROM "RevisionPendiente" WHERE "solucionId" = $1 AND tipo = 'ARTEFACTO' AND ref = $2 AND estado = 'PENDIENTE' LIMIT 1"#, &[B::T(sol.into()), B::T(clave.into())]).await?;
        if quedan.is_none() {
            catalogo_artefactos::registrar_derivacion(&st, sol, clave, &quien).await?;
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(clave: &str, entradas: &[&str], existe: bool) -> Value {
        json!({ "clave": clave, "entradas": entradas, "instancia": { "existe": existe } })
    }

    fn mapa() -> Vec<Value> {
        vec![
            f("acta", &[], true),
            f("spec", &["acta"], true),
            f("cuestionario", &["acta"], false),
            f("estimacion", &["cuestionario"], true),
            f("arquitectura", &["spec"], true),
            f("prd", &["acta"], true),
            f("requisitos", &["prd"], true),
            f("diseno", &["prd", "requisitos"], true),
            f("informe", &["requisitos"], true),
        ]
    }

    #[test]
    fn solo_marca_lo_directo_y_mira_a_traves_de_lo_que_no_existe() {
        let a = afectados_directos(&mapa(), "acta", false);
        assert!(a.contains(&"spec".to_string()) && a.contains(&"prd".to_string()));
        assert!(a.contains(&"estimacion".to_string()), "el cuestionario no existe: se mira a través de él");
        assert!(!a.contains(&"arquitectura".to_string()), "depende de la spec, que aún no ha cambiado");
        assert!(!a.contains(&"cuestionario".to_string()));
    }

    #[test]
    fn los_requisitos_solo_arrastran_si_cambiaron() {
        assert_eq!(afectados_directos(&mapa(), "prd", false), vec!["diseno".to_string()]);
        let a = afectados_directos(&mapa(), "prd", true);
        assert!(a.contains(&"informe".to_string()) && a.contains(&"diseno".to_string()) && !a.contains(&"requisitos".to_string()));
    }

    #[test]
    fn los_registros_historicos_no_se_revisan() {
        let mut m = mapa();
        let mut i = f("incidente", &["acta"], true);
        i["fuente"] = json!({ "tipo": "casos" });
        m.push(i);
        assert!(!afectados_directos(&m, "acta", false).contains(&"incidente".to_string()));
    }

    #[test]
    fn el_codigo_se_revisa_solo_si_hay_algo_publicado() {
        assert_eq!(codigo_afectado("spec_demo", true, false).len(), 1);
        assert!(codigo_afectado("spec_demo", false, true).is_empty());
        assert!(codigo_afectado("acta_diagnostico", true, true).is_empty());
        assert_eq!(codigo_afectado("disenoTecnico", true, true).len(), 2);
    }
}
