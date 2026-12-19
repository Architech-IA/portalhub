//! Lado público del probador visual: ver el informe, pedir una prueba y enviar los fallos a Atlas.

use super::*;

const MAX_VUELTAS: i64 = 2;

async fn leer(st: &AppState, id: &str) -> ApiResult<Value> {
    let f = fetch_json_opt(
        &st.pool,
        r#"SELECT jsonb_build_object('estado', CASE WHEN p.estado = 'probando' AND p."updatedAt" < NOW() - INTERVAL '3 minutes' THEN 'error' ELSE p.estado END,
             'vuelta', p.vuelta, 'informe', p.informe, 'tareaId', p."tareaId", 'tarea', b."taskCode", 'tareaEstado', b.status, 'updatedAt', p."updatedAt")
           FROM "ProbadorVisual" p LEFT JOIN "BacklogItem" b ON b.id = p."tareaId" WHERE p."solucionId" = $1"#,
        &[B::T(id.into())],
    )
    .await?;
    let mut v = f.unwrap_or_else(|| json!({ "estado": "sin_probar" }));
    let demo = fetch_json_opt(&st.pool, r#"SELECT to_jsonb(COALESCE("demoStatus" = 'LIVE', false)) FROM "Solucion" WHERE id = $1"#, &[B::T(id.into())]).await?;
    v["esDemo"] = demo.unwrap_or(Value::Bool(false));
    Ok(v)
}

pub(super) async fn obtener(State(st): State<AppState>, o: Opcional, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    usuario(&o)?;
    Ok(Json(leer(&st, &id).await?))
}

async fn exigir_escritura(st: &AppState, o: &Opcional, id: &str) -> ApiResult<()> {
    let u = usuario(o)?;
    if !super::ia::puede_escribir(st, id, &u.id).await {
        return Err(ApiError::forbidden("En este proyecto solo la persona asignada o un administrador puede probar y corregir la demo"));
    }
    Ok(())
}

pub(super) async fn probar(State(st): State<AppState>, o: Opcional, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    exigir_escritura(&st, &o, &id).await?;
    crate::routes::motor::llamar_t(&st, "/api/probador", json!({ "solucionId": id }), 30).await.map_err(ApiError::bad_request)?;
    Ok(Json(leer(&st, &id).await?))
}

/// Junta los fallos en una tarea del último sprint y la despacha a Atlas.
pub(super) async fn corregir(State(st): State<AppState>, o: Opcional, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    exigir_escritura(&st, &o, &id).await?;
    let p = leer(&st, &id).await?;
    if p["esDemo"] == true {
        return Err(ApiError::bad_request("Lo probado es la demo, que tiene su propio repositorio: corrige los fallos en la sesión de construir la demo"));
    }
    if p["estado"] != "con_fallos" || p["tareaId"].is_string() {
        return Err(ApiError::bad_request("No hay fallos pendientes de enviar"));
    }
    if p["vuelta"].as_i64().unwrap_or(1) > MAX_VUELTAS {
        return Err(ApiError::bad_request("Ya se hicieron dos vueltas de corrección: revisa a mano lo que sigue mal"));
    }
    let sprint = fetch_json_opt(
        &st.pool,
        r#"SELECT jsonb_build_object('id', id, 'codigo', "sprintCode") FROM "Sprint" WHERE "solucionId" = $1 AND COALESCE("sprintCode", '') <> '' ORDER BY "createdAt" DESC LIMIT 1"#,
        &[B::T(id.clone())],
    )
    .await?
    .ok_or_else(|| ApiError::bad_request("El proyecto no tiene un sprint con código: créalo en el Backlog"))?;
    let (sprint_id, codigo) = (sprint["id"].as_str().unwrap_or("").to_string(), sprint["codigo"].as_str().unwrap_or("").to_string());
    let fallos = p["informe"]["hallazgos"]
        .as_array()
        .map(|a| a.iter().enumerate().map(|(i, h)| format!("{}. [{}] {}: {}. Debe: {}", i + 1, h["gravedad"].as_str().unwrap_or("media"), h["pantalla"].as_str().unwrap_or(""), h["problema"].as_str().unwrap_or(""), h["esperado"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let tarea = new_id();
    let creado = fetch_json_opt(
        &st.pool,
        r#"WITH n AS (SELECT COALESCE(MAX(NULLIF(substring("taskCode" from '([0-9]+)$'), '')::int), 0) + 1 AS n FROM "BacklogItem" WHERE "sprintId" = $2),
             i AS (INSERT INTO "BacklogItem" (id, title, description, type, priority, status, "solucionId", "sprintId", "taskCode", "createdAt", "updatedAt")
                   SELECT $1, $3, $4, 'TASK', 'HIGH', 'BACKLOG', $5, $2, $6 || '-' || lpad(n.n::text, 3, '0'), NOW(), NOW() FROM n RETURNING "taskCode")
           SELECT jsonb_build_object('codigo', "taskCode") FROM i"#,
        &[
            B::T(tarea.clone()),
            B::T(sprint_id),
            B::T(format!("Corregir la demo: fallos del probador visual (vuelta {})", p["vuelta"].as_i64().unwrap_or(1))),
            B::T(format!("El probador visual usó la demo desplegada y encontró esto. Corrige cada punto sin romper lo demás:\n{fallos}")),
            B::T(id.clone()),
            B::T(codigo),
        ],
    )
    .await?;
    if creado.is_none() {
        return Err(ApiError::internal("No se pudo crear la tarea"));
    }
    exec(&st.pool, r#"UPDATE "ProbadorVisual" SET "tareaId" = $2 WHERE "solucionId" = $1"#, &[B::T(id.clone()), B::T(tarea.clone())]).await?;
    let st2 = st.clone();
    tokio::spawn(async move {
        if let Err(e) = crate::routes::motor::llamar_t(&st2, "/api/executor/dispatch", json!({ "taskId": tarea }), 3600).await {
            tracing::error!("[probador] no se pudo despachar la corrección: {e}");
        }
    });
    Ok(Json(leer(&st, &id).await?))
}
