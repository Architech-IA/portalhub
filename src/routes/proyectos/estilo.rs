//! Estilo visual elegido para la demo del proyecto. El portal genera el CSS y aquí solo se guarda y se le entrega a la IA.

use super::*;

const MAX_CODIGO: usize = 14_000;

const CAMPOS: &str = r#"jsonb_build_object('existe', true, 'seleccion', seleccion, 'actualizadoPor', "actualizadoPor", 'updatedAt', "updatedAt")"#;

pub(super) async fn obtener(State(st): State<AppState>, o: Opcional, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    usuario(&o)?;
    let f = fetch_json_opt(&st.pool, &format!(r#"SELECT {CAMPOS} FROM "ProyectoEstilo" WHERE "solucionId" = $1"#), &[B::T(id)]).await?;
    Ok(Json(f.unwrap_or_else(|| json!({ "existe": false }))))
}

pub(super) async fn guardar(State(st): State<AppState>, o: Opcional, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let u = usuario(&o)?;
    if !super::ia::puede_escribir(&st, &id, &u.id).await {
        return Err(ApiError::forbidden("En este proyecto solo la persona asignada o un administrador puede cambiar el estilo"));
    }
    let codigo = body["codigo"].as_str().unwrap_or("").trim().to_string();
    if !body["seleccion"].is_object() || codigo.is_empty() || codigo.chars().count() > MAX_CODIGO {
        return Err(ApiError::bad_request("Estilo no válido"));
    }
    let r = fetch_json_opt(
        &st.pool,
        &format!(r#"WITH up AS (INSERT INTO "ProyectoEstilo" ("solucionId", seleccion, codigo, "actualizadoPor") VALUES ($1, $2::jsonb, $3, $4)
              ON CONFLICT ("solucionId") DO UPDATE SET seleccion = EXCLUDED.seleccion, codigo = EXCLUDED.codigo, "actualizadoPor" = EXCLUDED."actualizadoPor", "updatedAt" = NOW() RETURNING *)
            SELECT {CAMPOS} FROM up"#),
        &[B::T(id), B::T(body["seleccion"].to_string()), B::T(codigo), B::T(u.nombre.clone())],
    )
    .await?;
    Ok(Json(r.unwrap_or_else(|| json!({ "existe": false }))))
}

/// Bloque para el prompt de las sesiones; vacío si el proyecto no tiene estilo.
pub(super) async fn para_prompt(st: &AppState, id: &str) -> String {
    let f = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('s', seleccion, 'c', codigo) FROM "ProyectoEstilo" WHERE "solucionId" = $1"#, &[B::T(id.into())]).await;
    let Ok(Some(f)) = f else { return String::new() };
    let t = |k: &str| f["s"][k].as_str().unwrap_or("").to_string();
    let fu = &f["s"]["fuentes"];
    let tipografia = match (fu["titulo"].as_str(), fu["cuerpo"].as_str(), fu["cifras"].as_str()) {
        (Some(a), Some(b), Some(c)) if t("tipografia") == "Personalizada" => format!("{a} para títulos, {b} para textos y {c} para cifras y tablas"),
        _ => t("tipografia"),
    };
    let layout = match (f["s"]["layout"]["n"].as_str(), f["s"]["layout"]["d"].as_str()) {
        (Some(n), Some(d)) => format!("\nDistribución de pantalla (layout) elegida: {n}. {d} Todas las pantallas de la aplicación usan esta distribución."),
        _ => String::new(),
    };
    format!(
        "\n\nESTILO VISUAL ELEGIDO PARA LA DEMO (lo decidió una persona en «Estilo visual»): fondo {}, paleta {}, tipografía {}, movimiento {}. Toda interfaz o maqueta que construyas o especifiques debe usar este código tal cual, sin inventar otro estilo:\n```css\n{}\n```{layout}",
        t("fondo"), f["s"]["paleta"]["n"].as_str().unwrap_or(""), tipografia, t("movimiento"), f["c"].as_str().unwrap_or("")
    )
}
