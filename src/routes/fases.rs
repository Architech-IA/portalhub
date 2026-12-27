//! Motor de fases — MASD-0024. Conduce un proyecto desde que es un lead hasta la entrega, sobre la
//! MISMA Solución: 6 fases de preventa (las etapas del lead) y 6 de ejecución. Cada fase trae sus
//! actividades (que se vuelven tareas del Backlog), sus entregables y una puerta con criterios que
//! una persona marca antes de pasar a la siguiente.
//!
//! - La plantilla vive en `plantillas/proyecto_completo.json` y se COPIA a `ProyectoFase.definicion`
//!   al iniciar: cambiar la plantilla después no altera los proyectos en curso.
//! - El estado del lead y la fase se mantienen sincronizados en ambos sentidos
//!   (`tras_actualizar_lead` lo llama `leads.rs`; avanzar/retroceder actualizan el lead).
//! - La puerta de Negociación pide el resultado: GANADO convierte la preventa en proyecto sobre la
//!   misma Solución (sin copiar nada) y PERDIDO cierra el lead.
//! - Mover fases es cosa de administradores; saltarse criterios (`forzar`) solo de un SUPERADMIN.

use std::sync::LazyLock;

use axum::{
    extract::{Path, State},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};

use crate::{
    error::{ApiError, ApiResult},
    session::Session,
    state::AppState,
    util::{exec, fetch_json, fetch_json_opt, fetch_text_opt, log_activity, new_id, s, s_no_vacio, B},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/proyectos/{id}/fases", get(obtener))
        .route("/api/proyectos/{id}/fases/iniciar", post(iniciar))
        .route("/api/proyectos/{id}/tipo", post(cambiar_tipo))
        .route("/api/proyectos/{id}/fases/criterio", post(criterio))
        .route("/api/proyectos/{id}/fases/entregable", post(entregable))
        .route("/api/proyectos/{id}/fases/actividad", post(actividad))
        .route("/api/proyectos/{id}/fases/avanzar", post(avanzar))
        .route("/api/proyectos/{id}/fases/retroceder", post(retroceder))
        .route("/api/proyectos/{id}/prd/versiones", get(prd_versiones))
        .route("/api/proyectos/{id}/prd/versiones/{version}", get(prd_version))
}

const PLANTILLA_JSON: &str = include_str!("../../plantillas/proyecto_completo.json");
const FASE_ARRANQUE: &str = "arranque";
/// Lugares donde vive lo que produce una fase (cada tipo se resuelve en `resolver_recursos`).
const TIPOS_RECURSO: [&str; 12] = [
    "LEAD_HUB", "PROPUESTAS", "HUB_PRD", "HUB_DISENO", "HUB_ARQUITECTURA", "HUB_PLAN", "HUB_CODIGO", "HUB_DESPLIEGUE", "BACKLOG", "SALA_CONTROL", "REUNIONES", "ADJUNTOS",
];

static BASE: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(PLANTILLA_JSON).expect("plantilla de fases inválida"));
const PLANTILLA_INTERNA_JSON: &str = include_str!("../../plantillas/iniciativa_interna.json");
static INTERNA: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(PLANTILLA_INTERNA_JSON).expect("plantilla interna inválida"));

/// Comercial = lo que se le vende a un cliente (PROJECT, DEMO, PARTNERSHIP). Interno = lo que ArchitechIA hace para sí misma (PRODUCT, INTERN).
/// Sale del campo `tipo` de la Solución: ese campo manda.
pub(crate) fn naturaleza_de_tipo(tipo: &str) -> &'static str {
    // La tabla de tipos de proyecto manda; si el tipo no está en ella (o aún no se cargó) vale la regla de siempre.
    if let Some(n) = super::tipos::naturaleza_guardada(tipo) {
        return n;
    }
    match tipo {
        "PRODUCT" | "INTERN" => "INTERNO",
        _ => "COMERCIAL",
    }
}

/// La plantilla de fábrica de un código (sin los ajustes del editor).
pub(super) fn base_de(codigo: &str) -> &'static Value {
    if codigo == "INICIATIVA_INTERNA" { &INTERNA } else { &BASE }
}

/// La plantilla VIGENTE de un tipo de solución: la de fábrica con los ajustes del editor superpuestos.
fn plantilla_de_tipo(tipo: &str) -> &'static Value {
    super::plantillas::efectiva(if naturaleza_de_tipo(tipo) == "INTERNO" { super::plantillas::INTERNA } else { super::plantillas::COMERCIAL })
}

/// Plantilla por el código que guarda cada proyecto al iniciarse (los proyectos viejos sin código usan la comercial).
fn plantilla_por_codigo(codigo: &str) -> &'static Value {
    super::plantillas::efectiva(codigo)
}

// ── Plantilla (funciones puras) ─────────────────────────────────────────────────────────────
pub(super) fn lista(def: &Value) -> &[Value] {
    def["fases"].as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

pub(super) fn indice(def: &Value, clave: &str) -> Option<usize> {
    lista(def).iter().position(|f| f["clave"] == clave)
}

fn clave_de(def: &Value, idx: usize) -> String {
    lista(def).get(idx).and_then(|f| f["clave"].as_str()).unwrap_or_default().to_string()
}

fn es_preventa(def: &Value, idx: usize) -> bool {
    lista(def).get(idx).map(|f| f["bloque"] == "PREVENTA").unwrap_or(false)
}

/// Comprueba que una plantilla es coherente antes de usarla (se corre en las pruebas y al iniciar).
pub(super) fn validar_plantilla(def: &Value) -> Result<(), String> {
    let fases = lista(def);
    if fases.is_empty() {
        return Err("la plantilla no tiene fases".into());
    }
    let mut claves: Vec<&str> = Vec::new();
    let mut estados_lead: Vec<&str> = Vec::new();
    let mut resultados = 0;
    let mut en_ejecucion = false;
    for (i, f) in fases.iter().enumerate() {
        let clave = f["clave"].as_str().filter(|c| !c.is_empty()).ok_or("fase sin clave")?;
        if claves.contains(&clave) {
            return Err(format!("clave de fase repetida: {clave}"));
        }
        claves.push(clave);
        if f["numero"].as_u64() != Some(i as u64 + 1) {
            return Err(format!("la fase {clave} no tiene el número {}", i + 1));
        }
        match f["bloque"].as_str() {
            Some("PREVENTA") | Some("DEFINICION") if !en_ejecucion => {}
            Some("PREVENTA") | Some("DEFINICION") => return Err(format!("{clave}: una fase de preventa o definición después de la ejecución")),
            Some("EJECUCION") => en_ejecucion = true,
            _ => return Err(format!("{clave}: bloque inválido")),
        }
        match (f["bloque"].as_str(), f["leadStatus"].as_str()) {
            (Some("PREVENTA"), Some(ls)) if !estados_lead.contains(&ls) => estados_lead.push(ls),
            (Some("PREVENTA"), _) => return Err(format!("{clave}: estado de lead faltante o repetido")),
            (_, Some(_)) => return Err(format!("{clave}: solo las fases de preventa se ligan a un estado de lead")),
            _ => {}
        }
        if f["puerta"]["criterios"].as_array().map(|c| c.is_empty()).unwrap_or(true) {
            return Err(format!("{clave}: la puerta no tiene criterios"));
        }
        if f["puerta"]["tipo"] == "RESULTADO" {
            resultados += 1;
        }
        if f["puerta"]["aprobador"].as_str().map(str::is_empty).unwrap_or(true) {
            return Err(format!("{clave}: la puerta no tiene aprobador"));
        }
        for r in f["recursos"].as_array().ok_or_else(|| format!("{clave}: sin recursos"))? {
            if !TIPOS_RECURSO.contains(&r["tipo"].as_str().unwrap_or_default()) {
                return Err(format!("{clave}: tipo de recurso desconocido {}", r["tipo"]));
            }
            if r["etiqueta"].as_str().map(str::is_empty).unwrap_or(true) {
                return Err(format!("{clave}: recurso sin etiqueta"));
            }
        }
        let acts = f["actividades"].as_array().ok_or_else(|| format!("{clave}: sin actividades"))?;
        let mut ac: Vec<&str> = Vec::new();
        for a in acts {
            let k = a["clave"].as_str().filter(|c| !c.is_empty()).ok_or_else(|| format!("{clave}: actividad sin clave"))?;
            if ac.contains(&k) {
                return Err(format!("{clave}: actividad repetida {k}"));
            }
            ac.push(k);
            if !matches!(a["tipo"].as_str(), Some("AGENTE") | Some("HUMANA")) {
                return Err(format!("{clave}/{k}: tipo de actividad inválido"));
            }
            for campo in ["titulo", "area", "backlogType", "prioridad"] {
                if a[campo].as_str().map(str::is_empty).unwrap_or(true) {
                    return Err(format!("{clave}/{k}: falta {campo}"));
                }
            }
        }
    }
    // La puerta de resultado (venta ganada o perdida) existe solo cuando hay preventa; las iniciativas internas no tienen venta.
    let hay_preventa = fases.iter().any(|f| f["bloque"] == "PREVENTA");
    let esperados = if hay_preventa { 1 } else { 0 };
    if resultados != esperados {
        return Err(format!("debe haber exactamente {esperados} puerta(s) de tipo RESULTADO"));
    }
    if hay_preventa {
        let r = fases.iter().position(|f| f["puerta"]["tipo"] == "RESULTADO").unwrap_or(0);
        if fases.get(r + 1).map(|f| f["bloque"] != "EJECUCION").unwrap_or(true) {
            return Err("la puerta de resultado debe estar justo antes de la ejecución".into());
        }
    }
    Ok(())
}

/// A dónde lleva un estado del lead.
#[derive(Debug, PartialEq)]
enum Destino {
    Fase(String),
    Ganado,
    Perdido,
    Ninguno,
}

fn destino_de_lead(def: &Value, status: &str, outcome: Option<&str>) -> Destino {
    if status == "RESULT" {
        return match outcome {
            Some("WON") => Destino::Ganado,
            Some("LOST") => Destino::Perdido,
            _ => Destino::Ninguno,
        };
    }
    lista(def)
        .iter()
        .find(|f| f["leadStatus"] == status)
        .and_then(|f| f["clave"].as_str())
        .map(|c| Destino::Fase(c.to_string()))
        .unwrap_or(Destino::Ninguno)
}

fn criterios_vacios(def: &Value) -> Value {
    let mut m = serde_json::Map::new();
    for f in lista(def) {
        let n = f["puerta"]["criterios"].as_array().map(|c| c.len()).unwrap_or(0);
        let v: Vec<Value> = (0..n).map(|_| json!({ "ok": false, "por": null, "en": null })).collect();
        m.insert(f["clave"].as_str().unwrap_or_default().to_string(), Value::Array(v));
    }
    Value::Object(m)
}

/// Criterios de una fase con su estado guardado: `[{texto, ok, por, en}]`.
pub(super) fn criterios_fase(def: &Value, guardados: &Value, idx: usize) -> Vec<Value> {
    let Some(f) = lista(def).get(idx) else { return vec![] };
    let g = guardados.get(f["clave"].as_str().unwrap_or_default()).and_then(|v| v.as_array());
    f["puerta"]["criterios"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .map(|(j, t)| {
                    let x = g.and_then(|g| g.get(j));
                    json!({
                        "texto": t,
                        "ok": x.map(|x| x["ok"] == true).unwrap_or(false),
                        "por": x.and_then(|x| x.get("por")).cloned().unwrap_or(Value::Null),
                        "en": x.and_then(|x| x.get("en")).cloned().unwrap_or(Value::Null),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn pendientes(def: &Value, guardados: &Value, idx: usize) -> Vec<String> {
    criterios_fase(def, guardados, idx)
        .iter()
        .filter(|c| c["ok"] != true)
        .map(|c| c["texto"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// La vista que consume la pantalla: una entrada por fase con su estado, criterios y actividades.
/// Entregables mínimos para cerrar una fase. Salen de la plantilla vigente: los proyectos en marcha también los tienen.
pub(super) fn requeridos_de_fase(plantilla: &str, fase: &str) -> Vec<Value> {
    lista(plantilla_por_codigo(plantilla)).iter().find(|f| f["clave"] == fase).and_then(|f| f["requeridos"].as_array().cloned()).unwrap_or_default()
}

/// Documentos de la fase con la clave que piden las herramientas de escritura: una línea por documento.
pub(super) fn claves_de_documentos(plantilla: &str, fase: &str) -> String {
    let l = requeridos_de_fase(plantilla, fase);
    l.iter().filter(|r| r["verifica"]["tipo"] == "documento_fase").map(|r| format!("- entregable=\"{}\" → «{}»", r["clave"].as_str().unwrap_or(""), r["titulo"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n")
}

/// Lo que una sesión abierta desde una actividad necesita saber: qué se pide y en qué documento se guarda.
pub(super) fn encargo_de_actividad(plantilla: &str, fase: &str, actividad: &str) -> Option<String> {
    let act = lista(plantilla_por_codigo(plantilla)).iter().find(|f| f["clave"] == fase)?["actividades"].as_array()?.iter().find(|a| a["clave"] == actividad)?.clone();
    let mut t = format!("ACTIVIDAD DE ESTA SESIÓN: «{}». {}", act["titulo"].as_str().unwrap_or(""), act["descripcion"].as_str().unwrap_or(""));
    let clave = entregable_de_actividad(plantilla, fase, &act);
    if let Some(r) = requeridos_de_fase(plantilla, fase).into_iter().find(|r| Some(r["clave"].as_str().unwrap_or("")) == clave.as_deref() && r["verifica"]["tipo"] == "documento_fase") {
        t.push_str(&format!("\nSu resultado es el documento «{}»: guárdalo con entregable=\"{}\". {}", r["titulo"].as_str().unwrap_or(""), r["clave"].as_str().unwrap_or(""), r["ayuda"].as_str().unwrap_or("")));
    }
    Some(t)
}

/// Título de la primera actividad creada de la fase, ligada a este entregable, que todavía no está hecha (ni cancelada).
fn actividad_pendiente(ctx: &Value, fase: &str, clave: &str) -> Option<String> {
    let pl = ctx["plantilla"].as_str()?;
    let acts: Vec<Value> = lista(plantilla_por_codigo(pl)).iter().find(|f| f["clave"] == fase).and_then(|f| f["actividades"].as_array().cloned()).unwrap_or_default();
    let filas = ctx["actividades"].as_array()?;
    acts.iter()
        .filter(|a| entregable_de_actividad(pl, fase, a).as_deref() == Some(clave))
        .find(|a| {
            let k = a["clave"].as_str().unwrap_or_default();
            filas.iter().any(|x| x["fase"] == fase && x["clave"] == k && !matches!(x["status"].as_str().unwrap_or(""), "DONE" | "CANCELLED"))
        })
        .map(|a| a["titulo"].as_str().unwrap_or("actividad").to_string())
}

/// La actividad que produce este entregable ya está hecha.
fn actividad_hecha(ctx: &Value, fase: &str, clave: &str) -> bool {
    let pl = ctx["plantilla"].as_str().unwrap_or("");
    let acts: Vec<Value> = lista(plantilla_por_codigo(pl)).iter().find(|f| f["clave"] == fase).and_then(|f| f["actividades"].as_array().cloned()).unwrap_or_default();
    let filas = ctx["actividades"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
    acts.iter().filter(|a| entregable_de_actividad(pl, fase, a).as_deref() == Some(clave)).any(|a| filas.iter().any(|x| x["fase"] == fase && x["clave"] == a["clave"] && x["status"] == "DONE"))
}

/// Qué falta para dar por enviada la propuesta comercial: aprobar la versión actual con su valor y registrar su envío.
fn envio_propuesta(ctx: &Value) -> (bool, String) {
    let dinero = |x: &Value| format!("${}", super::orion::miles_es(x["valor"].as_f64().unwrap_or(0.0)));
    let t = |x: &Value, k: &str| x[k].as_str().unwrap_or("—").to_string();
    let (e, a) = (&ctx["propuestaEnvio"]["envio"], &ctx["propuestaEnvio"]["aprobacion"]);
    let actual = ctx["docs"]["propuesta"]["propuesta_comercial"]["version"].as_i64().unwrap_or(0);
    if e.is_object() {
        return (true, format!("Versión {} enviada el {} por {} · {} · la registró {} · la aprobó {}", e["version"], t(e, "fecha"), t(e, "canal"), dinero(e), t(e, "por"), t(e, "aprobo")));
    }
    if !a.is_object() {
        return (false, "Falta que un administrador apruebe la propuesta comercial y su valor".into());
    }
    if a["version"].as_i64() != Some(actual) {
        return (false, format!("Se aprobó la versión {}, pero el texto cambió: falta aprobar la versión {actual}", a["version"]));
    }
    (false, format!("Versión {actual} aprobada por {} por {}: falta registrar su envío al cliente", t(a, "por"), dinero(a)))
}

/// Mientras el proyecto está en la fase Propuesta, el módulo de ventas no puede darla por enviada sin un envío registrado desde su documento.
pub(crate) async fn exigir_envio_registrado(st: &AppState, lead: Option<&str>, antes: Option<&str>, estado: Option<&str>) -> Result<(), ApiError> {
    let (Some(lead), Some(e)) = (lead, estado) else { return Ok(()) };
    if antes == Some(e) || !matches!(e, "SENT" | "UNDER_REVIEW" | "ACCEPTED") {
        return Ok(());
    }
    let falta = fetch_text_opt(
        &st.pool,
        r#"SELECT s.id FROM "Solucion" s JOIN "ProyectoFase" f ON f."solucionId" = s.id
            WHERE s."leadId" = $1 AND f.estado = 'EN_CURSO' AND f."faseActual" = 'propuesta' AND f.plantilla = 'PROYECTO_COMPLETO'
              AND NOT EXISTS (SELECT 1 FROM "Documento" d WHERE d."solucionId" = s.id AND d."aprobacionId" IS NOT NULL) LIMIT 1"#,
        &[B::T(lead.into())],
    )
    .await?;
    match falta {
        Some(_) => Err(ApiError::bad_request("Esta propuesta se aprueba y se registra como enviada desde el proyecto: Oficina › Proyectos › fase Propuesta › documento «Propuesta comercial»")),
        None => Ok(()),
    }
}

/// Evalúa un entregable requerido con lo que el sistema ya sabe (ctx) y lo que una persona marcó a mano (ctx.manuales).
fn evaluar_requerido(r: &Value, lead_status: &str, ctx: &Value, fase: &str) -> Value {
    let v = &r["verifica"];
    let tipo = v["tipo"].as_str().unwrap_or("manual");
    let clave = r["clave"].as_str().unwrap_or_default();
    let mut artefacto: Option<&str> = None;
    let (ok, detalle): (bool, String) = match tipo {
        "reunion_lead" => {
            let n = ctx["reuniones"].as_i64().unwrap_or(0);
            if n > 0 { (true, format!("{n} reunión(es) registradas en el lead")) } else { (false, "Ninguna reunión registrada en el lead".into()) }
        }
        "documento" => {
            let k = v["clave"].as_str().unwrap_or("prd");
            artefacto = Some(match k { "diseno" => "diseno", "plan" => "plan-ejec", _ => "prd" });
            let d = &ctx[k];
            if let Some(m) = v["min_requisitos"].as_i64() {
                let n = d["requisitos"].as_i64().unwrap_or(0);
                (n >= m, format!("{n} requisito(s) en el documento (mínimo {m})"))
            } else if v["aprobado"] == true {
                let e = d["estado"].as_str().unwrap_or("BORRADOR");
                (d["tiene"] == true && e == "APROBADO", if d["tiene"] != true { "Sin contenido todavía".into() } else { format!("Estado: {}", match e { "APROBADO" => "aprobado", "EN_REVISION" => "en revisión", _ => "borrador" }) })
            } else {
                (d["tiene"] == true, if d["tiene"] == true { "Tiene contenido".into() } else { "Sin contenido todavía".into() })
            }
        }
        "documento_fase" => {
            let d = &ctx["docs"][fase][clave];
            let n = d["chars"].as_i64().unwrap_or(0);
            let prop = if d["propuesta"] == true { " · la IA dejó una propuesta: ábrelo y revísala" } else { "" };
            // La propuesta comercial no termina al escribirla: se cumple cuando se registra el envío de una versión aprobada.
            if n > 0 && fase == "propuesta" && clave == "propuesta_comercial" { envio_propuesta(ctx) } else if n > 0 { (true, format!("Documento escrito en el portal ({n} caracteres, versión {}){prop}", d["version"].as_i64().unwrap_or(1))) } else { (false, format!("Documento sin escribir todavía{prop}")) }
        }
        "arquitectura" => {
            artefacto = Some("arquitectura");
            let n = ctx["arquitecturaNodos"].as_i64().unwrap_or(0);
            let m = v["min"].as_i64().unwrap_or(1);
            if v["modelo"] == true {
                let e = ctx["entidades"].as_i64().unwrap_or(0);
                (n >= m && e >= 1, format!("{n} componente(s) en el diagrama (mínimo {m}) · {e} entidad(es) en el modelo de datos (mínimo 1)"))
            } else {
                (n >= m, format!("{n} componente(s) en el diagrama (mínimo {m})"))
            }
        }
        "propuesta" => {
            let buenos: Vec<&str> = v["estados"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
            let hay = ctx["propuestas"].as_array().map(|a| a.iter().any(|p| p["status"].as_str().map(|s| buenos.contains(&s)).unwrap_or(false))).unwrap_or(false);
            if hay { (true, "La propuesta del lead está en el estado requerido".into()) } else { (false, format!("La propuesta debe estar: {}", buenos.iter().map(|s| traduccion_propuesta(s)).collect::<Vec<_>>().join(" / ").to_lowercase())) }
        }
        "tareas" => {
            let t = &ctx["tareas"];
            let (total, hechas, fallidas) = (t["total"].as_i64().unwrap_or(0), t["hechas"].as_i64().unwrap_or(0), t["fallidas"].as_i64().unwrap_or(0));
            let min = v["min"].as_i64().unwrap_or(1);
            let hmin = v["hechas_min"].as_i64().unwrap_or(0);
            let sin_f = v["sin_fallidas"] == true;
            (total >= min && hechas >= hmin && (!sin_f || fallidas == 0), format!("{hechas} de {total} tareas hechas{}", if fallidas > 0 { format!(", {fallidas} fallida(s)") } else { String::new() }))
        }
        "lead_registrado" => {
            if ctx["leadId"].as_str().map(|l| !l.is_empty()).unwrap_or(false) { (true, "Registrado en el módulo de leads".into()) } else { (false, "El proyecto no está ligado a un lead del módulo de leads".into()) }
        }
        "ficha_cliente" => {
            let basica = v["nivel"].as_str() == Some("basica");
            let (sok, stot, sfal) = if basica { ("okEsencial", "totalEsencial", "faltanEsenciales") } else { ("ok", "total", "faltan") };
            let (ok, total) = (ctx["ficha"][sok].as_i64().unwrap_or(0), ctx["ficha"][stot].as_i64().unwrap_or(0));
            let faltan: Vec<&str> = ctx["ficha"][sfal].as_array().map(|a| a.iter().filter_map(|x| x["etiqueta"].as_str()).take(4).collect()).unwrap_or_default();
            (total > 0 && ok == total, if total > 0 && ok < total { format!("{ok} de {total} datos {}de la ficha: faltan {}", if basica { "esenciales " } else { "" }, faltan.join(", ")) } else { format!("{ok} de {total} datos {}de la ficha", if basica { "esenciales " } else { "" }) })
        }
        "ficha_contacto" => {
            let rol = v["rol"].as_str().unwrap_or_default();
            let hay = ctx["ficha"]["roles"].as_array().map(|a| a.iter().any(|r| r == rol)).unwrap_or(false);
            let quien = match rol { "REPRESENTANTE_LEGAL" => "el representante legal", "FIRMANTE" => "quién firma la aceptación y el cierre", _ => "quién decide la compra" };
            if hay { (true, format!("Identificado: {quien}")) } else { (false, format!("Falta identificar {quien} en la ficha del cliente")) }
        }
        "despliegue" => {
            // La fase Demo se cumple con la URL propia de la demo (separada del proyecto final).
            let demo = ctx["demoUrl"].as_str().filter(|u| fase == "demo" && !u.is_empty());
            let url = ctx["deployUrl"].as_str().filter(|u| !u.is_empty());
            match (demo, url) {
                (Some(u), _) => (true, format!("Demo publicada: {u}")),
                (None, Some(u)) => (true, format!("En producción: {u}")),
                _ => (false, "Sin URL de despliegue registrada".into()),
            }
        }
        "probador" => match ctx["probador"].as_str() {
            Some("aprobada") => (true, "La demo pasó el probador visual".into()),
            Some("con_fallos") => (false, "El probador visual encontró fallos: corrígelos y vuelve a probar".into()),
            Some("probando") => (false, "El probador visual está probando la demo".into()),
            Some("error") => (false, "El probador visual no pudo terminar: vuelve a lanzarlo".into()),
            _ => (false, "La demo todavía no se probó con el probador visual".into()),
        },
        // No todos los proyectos llevan video: cerrar la actividad sin crearlo también cumple
        "video_demo" => match ctx["videos"].as_i64().unwrap_or(0) {
            0 if actividad_hecha(ctx, fase, clave) => (true, "Este proyecto no lleva video de la demo".into()),
            0 => (false, "Falta crear el video. Si este proyecto no lo lleva, marca la actividad como hecha".into()),
            1 => (true, "Video listo para enviar".into()),
            n => (true, format!("Video listo para enviar ({n} versiones)")),
        },
        _ => {
            let m = &ctx["manuales"][fase][clave];
            if m["ok"] == true { (true, "Marcado como listo".into()) } else { (false, "Sin marcar".into()) }
        }
    };
    // Un entregable ligado a una actividad de la fase solo cuenta cuando esa actividad está hecha
    let (ok, detalle) = match actividad_pendiente(ctx, fase, clave) {
        Some(t) if ok => (false, format!("Falta cerrar la actividad «{t}»")),
        _ => (ok, detalle),
    };
    let m = &ctx["manuales"][fase][clave];
    let es_manual = !matches!(tipo, "reunion_lead" | "documento" | "documento_fase" | "arquitectura" | "propuesta" | "tareas" | "despliegue" | "probador" | "video_demo" | "lead_registrado" | "ficha_cliente" | "ficha_contacto");
    json!({
        "clave": clave, "titulo": r["titulo"], "ayuda": r["ayuda"], "estructura": r["estructura"], "tipo": tipo, "formato": r["formato"].as_str().unwrap_or_else(|| super::plantillas::formato_automatico(tipo)), "ok": ok, "detalle": detalle, "escrito": tipo == "documento_fase" && ctx["docs"][fase][clave]["chars"].as_i64().unwrap_or(0) > 0, "manual": es_manual, "artefacto": artefacto,
        "evidencia": if es_manual { m["evidencia"].clone() } else { Value::Null }, "por": if es_manual { m["por"].clone() } else { Value::Null }, "en": if es_manual { m["en"].clone() } else { Value::Null },
    })
}

/// Los entregables requeridos de una fase, evaluados. Sin plantilla en el contexto (vista previa sin iniciar) también se muestran, sin marcas manuales.
fn requeridos_vista(ctx: &Value, fase: &str, lead_status: &str) -> Vec<Value> {
    requeridos_de_fase(ctx["plantilla"].as_str().unwrap_or(""), fase).iter().map(|r| evaluar_requerido(r, lead_status, ctx, fase)).collect()
}

/// Entregables obligatorios de la fase con su estado actual, en texto para el prompt de una sesión.
/// Así cada sesión sabe qué falta producir y qué ya está cumplido.
pub(super) async fn entregables_para_sesion(st: &AppState, sol: &str, fase: &str) -> Option<String> {
    let est = cargar(st, sol).await.ok()??;
    let def = &est["definicion"];
    let lead_id = lead_de(st, sol).await.ok()?;
    let mut ctx = contexto_recursos(st, sol, lead_id.as_deref()).await.ok()?;
    ctx["plantilla"] = est["plantilla"].clone();
    ctx["manuales"] = est["entregables"].clone();
    ctx["actividades"] = Value::Array(filas_actividades(st, sol).await);
    let ls = indice(def, fase).and_then(|i| lista(def)[i]["leadStatus"].as_str().map(String::from)).unwrap_or_default();
    let v = requeridos_vista(&ctx, fase, &ls);
    if v.is_empty() {
        return None;
    }
    let lineas: Vec<String> = v
        .iter()
        .map(|r| {
            let (ok, det) = (r["ok"] == true, r["detalle"].as_str().unwrap_or(""));
            format!("- [{}] {}{}{}", if ok { "x" } else { " " }, r["titulo"].as_str().unwrap_or(""), if det.is_empty() { String::new() } else { format!(" — {det}") }, if ok { String::new() } else { format!(". Qué hacer: {}", r["ayuda"].as_str().unwrap_or("")) })
        })
        .collect();
    Some(lineas.join("
"))
}

/// Bloque (PREVENTA / EJECUCION…) de una fase según la plantilla vigente.
pub(super) fn bloque_de_fase(plantilla: &str, fase: &str) -> Option<String> {
    lista(plantilla_por_codigo(plantilla)).iter().find(|f| f["clave"] == fase).and_then(|f| f["bloque"].as_str().map(String::from))
}

/// Roles de sesión de una fase. Salen de la plantilla vigente (las definiciones guardadas antes de que existieran no los traen).
pub(super) fn roles_de_fase(plantilla: &str, fase: &str) -> Vec<Value> {
    lista(plantilla_por_codigo(plantilla)).iter().find(|f| f["clave"] == fase).and_then(|f| f["sesiones"].as_array().cloned()).unwrap_or_default()
}

fn vista_fases(def: &Value, fase_actual: &str, estado: &str, criterios: &Value, acts: &[Value], ctx: &Value) -> Vec<Value> {
    let cur = indice(def, fase_actual).unwrap_or(0);
    lista(def)
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let clave = f["clave"].as_str().unwrap_or_default();
            let est = if estado == "COMPLETADO" || i < cur {
                "HECHA"
            } else if i == cur {
                if estado == "CERRADO_PERDIDO" { "CERRADA" } else { "ACTUAL" }
            } else {
                "PENDIENTE"
            };
            let crit = criterios_fase(def, criterios, i);
            let req = requeridos_vista(ctx, clave, f["leadStatus"].as_str().unwrap_or_default());
            let req_ok = req.iter().all(|x| x["ok"] == true);
            // Con el proyecto iniciado (ctx trae su plantilla) la puerta también exige los entregables.
            let cumplida = crit.iter().all(|c| c["ok"] == true) && (!ctx["plantilla"].is_string() || req_ok);
            let items: Vec<Value> = f["actividades"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|t| {
                            let k = t["clave"].as_str().unwrap_or_default();
                            let fila = acts.iter().find(|x| x["fase"] == clave && x["clave"] == k);
                            json!({
                                "clave": k, "titulo": t["titulo"], "tipo": t["tipo"], "area": t["area"],
                                "creada": fila.is_some(),
                                "backlogItemId": fila.map(|x| x["backlogItemId"].clone()).unwrap_or(Value::Null),
                                "taskCode": fila.map(|x| x["taskCode"].clone()).unwrap_or(Value::Null),
                                "status": fila.map(|x| x["status"].clone()).unwrap_or(Value::Null),
                                "destino": destino_actividad(ctx["plantilla"].as_str().unwrap_or(""), clave, t),
                                "assigneeName": fila.map(|x| x["assigneeName"].clone()).unwrap_or(Value::Null),
                                "entregable": entregable_de_actividad(ctx["plantilla"].as_str().unwrap_or(""), clave, t)
                                    .and_then(|e| req.iter().find(|r| r["clave"] == e.as_str()).map(|r| json!({ "clave": r["clave"], "titulo": r["titulo"], "ok": r["ok"], "manual": r["manual"] }))),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let hechas = items.iter().filter(|x| x["status"] == "DONE").count();
            json!({
                "clave": clave, "numero": f["numero"], "bloque": f["bloque"], "nombre": f["nombre"], "objetivo": f["objetivo"],
                "estado": est, "entregables": f["entregables"],
                "puerta": { "aprobador": f["puerta"]["aprobador"], "tipo": f["puerta"]["tipo"], "criterios": crit, "cumplida": cumplida, "entregablesOk": req_ok },
                "requeridos": req,
                "actividades": { "total": items.len(), "hechas": hechas, "items": items },
                "recursos": resolver_recursos(f, ctx),
                "sesiones": roles_de_fase(ctx["plantilla"].as_str().unwrap_or(""), clave),
            })
        })
        .collect()
}

// ── Dónde está lo de cada fase ──────────────────────────────────────────────────────────────
fn traduccion_propuesta(s: &str) -> &str {
    match s {
        "DRAFT" => "Borrador", "SENT" => "Enviada", "UNDER_REVIEW" => "En revisión", "ACCEPTED" => "Aceptada", "REJECTED" => "Rechazada", otro => otro,
    }
}

/// Resume un documento del hub (PRD, diseño, plan) guardado como JSON en la Solución: si tiene contenido, su estado y los requisitos con tarea.
fn estado_documento(texto: Option<&str>) -> Value {
    let v: Value = texto.and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null);
    let tiene = v.as_object().map(|o| o.iter().any(|(k, x)| {
        k != "estadoDocumento" && match x {
            Value::String(s) => !s.trim().is_empty(),
            Value::Array(a) => !a.is_empty(),
            Value::Object(m) => !m.is_empty(),
            _ => false,
        }
    })).unwrap_or(false);
    let reqs = v["requisitos"].as_array().cloned().unwrap_or_default();
    let con = reqs.iter().filter(|r| r["backlogItemId"].as_str().map(|s| !s.is_empty()).unwrap_or(false)).count();
    json!({ "tiene": tiene, "estado": v["estadoDocumento"].as_str().unwrap_or("BORRADOR"), "requisitos": reqs.len(), "conBacklog": con })
}

fn texto_documento(d: &Value, con_requisitos: bool) -> (String, &'static str) {
    if d["tiene"] != true {
        return ("Sin contenido todavía".into(), "vacio");
    }
    let base = match d["estado"].as_str() { Some("APROBADO") => ("Aprobado", "ok"), Some("EN_REVISION") => ("En revisión", "medio"), _ => ("Borrador", "medio") };
    let reqs = d["requisitos"].as_i64().unwrap_or(0);
    if con_requisitos && reqs > 0 {
        (format!("{} · {}/{} requisitos con tarea", base.0, d["conBacklog"], reqs), base.1)
    } else {
        (base.0.to_string(), base.1)
    }
}

/// Convierte los recursos de una fase en "dónde está": etiqueta, estado actual, y a dónde ir (enlace o panel del proyecto).
fn resolver_recursos(fase: &Value, ctx: &Value) -> Vec<Value> {
    let sol = ctx["solucionId"].as_str().unwrap_or_default();
    let lead = ctx["leadId"].as_str();
    // Los proyectos iniciados antes de que existieran los recursos usan los de la plantilla vigente.
    let recursos = fase["recursos"].as_array().cloned().or_else(|| {
        lista(plantilla_por_codigo(ctx["plantilla"].as_str().unwrap_or(""))).iter().find(|f| f["clave"] == fase["clave"]).and_then(|f| f["recursos"].as_array().cloned())
    }).unwrap_or_default();
    let hub = |seccion: &str| format!("/solutions/pilots/{sol}?seccion={seccion}");
    recursos
        .iter()
        .filter(|r| r["tipo"] != "LEAD_HUB")
        .map(|r| {
            let tipo = r["tipo"].as_str().unwrap_or_default();
            let (estado, nivel, href, panel): (String, &str, Option<String>, Option<&str>) = match tipo {
                // Antes era el Lead Hub; ahora son las notas y archivos de la fase dentro del proyecto.
                "LEAD_HUB" => {
                    let h = &ctx["notas"][fase["clave"].as_str().unwrap_or_default()];
                    let (chars, arch) = (h["chars"].as_i64().unwrap_or(0), h["archivos"].as_i64().unwrap_or(0));
                    let archivos = if arch > 0 { format!(" y {arch} archivo{}", if arch == 1 { "" } else { "s" }) } else { String::new() };
                    if chars > 0 { (format!("Notas con contenido{archivos}"), "ok", None, None) } else if arch > 0 { (format!("Sin notas, con {arch} archivo(s)"), "medio", None, None) } else { ("Sin notas todavía".into(), "vacio", None, None) }
                }
                "PROPUESTAS" => match ctx["propuestas"].as_array().filter(|a| !a.is_empty()) {
                    None => ("Sin propuestas".into(), "vacio", None, None),
                    Some(a) => {
                        let ultima = &a[0];
                        let st = ultima["status"].as_str().unwrap_or_default();
                        let nivel = if matches!(st, "SENT" | "ACCEPTED") { "ok" } else { "medio" };
                        (format!("{} propuesta{} · la última: {}", a.len(), if a.len() == 1 { "" } else { "s" }, traduccion_propuesta(st)), nivel, ultima["id"].as_str().map(|i| format!("/proposals/{i}")), None)
                    }
                },
                "HUB_PRD" => { let (t, n) = texto_documento(&ctx["prd"], true); (t, n, Some(hub("prd")), None) }
                "HUB_DISENO" => { let (t, n) = texto_documento(&ctx["diseno"], false); (t, n, Some(hub("diseno")), None) }
                "HUB_ARQUITECTURA" => {
                    let n = ctx["arquitecturaNodos"].as_i64().unwrap_or(0);
                    if n > 0 { (format!("{n} componente{} en el diagrama", if n == 1 { "" } else { "s" }), "ok", Some(hub("arquitectura")), None) } else { ("Sin diagrama todavía".into(), "vacio", Some(hub("arquitectura")), None) }
                }
                "HUB_PLAN" => { let (t, n) = texto_documento(&ctx["plan"], false); (t, n, Some(hub("plan-ejec")), None) }
                "HUB_CODIGO" => match ctx["repositorio"].as_str().filter(|r| !r.is_empty()) {
                    Some(r) => (format!("Repositorio: {r}"), "ok", Some(hub("codigo")), None),
                    None => ("Sin repositorio".into(), "vacio", Some(hub("codigo")), None),
                },
                "HUB_DESPLIEGUE" => {
                    let url = ctx["deployUrl"].as_str().filter(|u| !u.is_empty());
                    let stt = ctx["deployStatus"].as_str().filter(|u| !u.is_empty());
                    let href = Some(format!("/solutions/pilots/{sol}"));
                    match (url, stt) {
                        (Some(u), _) => (format!("Desplegado en {u}"), "ok", href, None),
                        (None, Some(s)) => (format!("Estado: {s}"), "medio", href, None),
                        _ => ("Sin despliegue".into(), "vacio", href, None),
                    }
                }
                "BACKLOG" => {
                    let t = &ctx["tareas"];
                    let (total, hechas) = (t["total"].as_i64().unwrap_or(0), t["hechas"].as_i64().unwrap_or(0));
                    if total == 0 { ("Sin tareas".into(), "vacio", Some("/backlog/solution".into()), None) } else { (format!("{hechas}/{total} tareas del proyecto hechas"), if hechas == total { "ok" } else { "medio" }, Some("/backlog/solution".into()), None) }
                }
                "SALA_CONTROL" => {
                    let t = &ctx["tareas"];
                    let (en_curso, fallidas) = (t["enCurso"].as_i64().unwrap_or(0), t["fallidas"].as_i64().unwrap_or(0));
                    if fallidas > 0 { (format!("{fallidas} tarea{} fallida{}", if fallidas == 1 { "" } else { "s" }, if fallidas == 1 { "" } else { "s" }), "aviso", None, Some("ejecucion")) }
                    else if en_curso > 0 { (format!("{en_curso} en curso"), "ok", None, Some("ejecucion")) }
                    else { ("Nada corriendo".into(), "vacio", None, Some("ejecucion")) }
                }
                "REUNIONES" => ("Las reuniones aún no se ligan a un lead: búscala por título".into(), "aviso", Some("/meetings".into()), None),
                "ADJUNTOS" => {
                    let n = ctx["adjuntos"].as_i64().unwrap_or(0);
                    if n > 0 { (format!("{n} adjunto{}", if n == 1 { "" } else { "s" }), "ok", None, Some("adjuntos")) } else { ("Sin adjuntos".into(), "vacio", None, Some("adjuntos")) }
                }
                _ => ("".into(), "vacio", None, None),
            };
            json!({ "tipo": tipo, "etiqueta": r["etiqueta"], "descripcion": r["descripcion"], "estado": estado, "nivel": nivel, "href": href, "panel": panel })
        })
        .collect()
}

/// Reúne lo que hace falta para decir dónde está cada cosa: notas del Lead Hub, propuestas, documentos del hub, repositorio, despliegue, tareas y adjuntos.
async fn contexto_recursos(st: &AppState, sol: &str, lead_id: Option<&str>) -> Result<Value, ApiError> {
    let s = fetch_json_opt(
        &st.pool,
        r#"SELECT jsonb_build_object('repositorio', repositorio, 'deployUrl', "deployUrl", 'deployStatus', "deployStatus", 'demoUrl', "demoUrl", 'probador', (SELECT estado FROM "ProbadorVisual" WHERE "solucionId" = $1), 'videos', (SELECT COUNT(*) FROM "VideoDemo" WHERE "solucionId" = $1 AND estado = 'LISTO'), 'prd', prd, 'diseno', "disenoTecnico", 'plan', "planEjecucion", 'arquitectura', arquitectura,
                  'adjuntos', (SELECT COUNT(*) FROM "ProyectoAdjunto" a WHERE a."solucionId" = $1),
                  'tareas', (SELECT jsonb_build_object('total', COUNT(*), 'hechas', COUNT(*) FILTER (WHERE b.status = 'DONE'), 'enCurso', COUNT(*) FILTER (WHERE b.status = 'IN_PROGRESS'),
                                    'fallidas', COUNT(*) FILTER (WHERE b.status = 'FAILED')) FROM "BacklogItem" b WHERE b."solucionId" = $1))
             FROM "Solucion" WHERE id = $1"#,
        &[B::T(sol.into())],
    )
    .await?
    .unwrap_or(Value::Null);
    let mut ctx = json!({
        "solucionId": sol, "leadId": lead_id, "repositorio": s["repositorio"], "deployUrl": s["deployUrl"], "deployStatus": s["deployStatus"], "demoUrl": s["demoUrl"], "probador": s["probador"], "videos": s["videos"],
        "adjuntos": s["adjuntos"], "tareas": s["tareas"],
        "arquitecturaNodos": s["arquitectura"].as_str().and_then(|a| serde_json::from_str::<Value>(a).ok()).and_then(|a| a["nodes"].as_array().map(|n| n.len())).unwrap_or(0),
        "entidades": s["diseno"].as_str().and_then(|a| serde_json::from_str::<Value>(a).ok()).and_then(|a| a["entidades"].as_array().map(|n| n.len())).unwrap_or(0),
        "prd": estado_documento(s["prd"].as_str()), "diseno": estado_documento(s["diseno"].as_str()), "plan": estado_documento(s["plan"].as_str()),
        "leadHub": {}, "notas": {}, "propuestas": [], "reuniones": 0,
    });
    let notas = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('fase', n.fase, 'content', n.contenido, 'archivos', (SELECT COUNT(*) FROM "ProyectoNotaArchivo" a WHERE a."notaId" = n.id))), '[]'::jsonb) FROM "ProyectoNota" n WHERE n."solucionId" = $1"#,
        &[B::T(sol.into())],
    )
    .await?;
    for n in notas.as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let chars = crate::routes::aichat::texto_fase(n["content"].as_str().unwrap_or("")).trim().chars().count();
        ctx["notas"][n["fase"].as_str().unwrap_or_default()] = json!({ "chars": chars, "archivos": n["archivos"] });
    }
    // Documentos que se escriben en el portal: cuánto texto tiene cada uno
    let docs = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('fase', "faseClave", 'clave', "entregableClave", 'chars', char_length(btrim(contenido)), 'version', version, 'propuesta', propuesta IS NOT NULL)), '[]'::jsonb) FROM "ProyectoDocumento" WHERE "solucionId" = $1"#,
        &[B::T(sol.into())],
    )
    .await?;
    ctx["docs"] = json!({});
    for d in docs.as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        ctx["docs"][d["fase"].as_str().unwrap_or_default()][d["clave"].as_str().unwrap_or_default()] = d.clone();
    }
    ctx["propuestaEnvio"] = fetch_json(
        &st.pool,
        r#"SELECT jsonb_build_object(
             'aprobacion', (SELECT jsonb_build_object('version', a.version, 'valor', a.valor, 'por', a."aprobadoPorNombre") FROM "PropuestaAprobacion" a
                             WHERE a."solucionId" = $1 AND a."faseClave" = 'propuesta' AND a."entregableClave" = 'propuesta_comercial' ORDER BY a."createdAt" DESC LIMIT 1),
             'envio', (SELECT jsonb_build_object('version', d."versionOrigen", 'valor', d."valorPropuesta", 'fecha', to_char(d."enviadoEn" AT TIME ZONE 'America/Bogota', 'YYYY-MM-DD'), 'canal', d.canal, 'por', d."creadoPorNombre", 'aprobo', a."aprobadoPorNombre")
                         FROM "Documento" d LEFT JOIN "PropuestaAprobacion" a ON a.id = d."aprobacionId" WHERE d."solucionId" = $1 AND d."aprobacionId" IS NOT NULL ORDER BY d."createdAt" DESC LIMIT 1))"#,
        &[B::T(sol.into())],
    )
    .await?;
    if let Some(l) = lead_id {
        let filas = fetch_json(
            &st.pool,
            r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('phase', h.phase, 'content', h.content, 'archivos', (SELECT COUNT(*) FROM "ProyectoNotaArchivoLead" f WHERE f."hubId" = h.id))), '[]'::jsonb)
                 FROM "ProyectoNotaLead" h WHERE h."leadId" = $1"#,
            &[B::T(l.into())],
        )
        .await?;
        for f in filas.as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            let fase = f["phase"].as_str().unwrap_or_default();
            let chars = crate::routes::aichat::texto_fase(f["content"].as_str().unwrap_or("")).trim().chars().count();
            ctx["leadHub"][fase] = json!({ "chars": chars, "archivos": f["archivos"] });
        }
        ctx["propuestas"] = fetch_json(
            &st.pool,
            r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('id', id, 'title', title, 'status', status::text, 'amount', amount) ORDER BY "updatedAt" DESC), '[]'::jsonb) FROM "Proposal" WHERE "leadId" = $1"#,
            &[B::T(l.into())],
        )
        .await?;
        ctx["reuniones"] = json!(fetch_text_opt(&st.pool, r#"SELECT COUNT(*)::text FROM "Activity" WHERE "leadId" = $1 AND type::text = 'MEETING'"#, &[B::T(l.into())]).await?.and_then(|n| n.parse::<i64>().ok()).unwrap_or(0));
    }
    ctx["ficha"] = super::ficha::completitud_de(st, sol).await;
    Ok(ctx)
}

// ── Quién actúa ─────────────────────────────────────────────────────────────────────────────
struct Actor {
    id: Option<String>,
    nombre: String,
    super_admin: bool,
}

fn actor(se: &Session) -> Actor {
    if se.is_service || se.id.is_empty() {
        Actor { id: None, nombre: "Sistema".into(), super_admin: false }
    } else {
        let nombre = if se.name.is_empty() { se.email.clone() } else { se.name.clone() };
        Actor { id: Some(se.id.clone()), nombre, super_admin: se.role == "SUPERADMIN" }
    }
}

fn exigir_puede(se: &Session) -> Result<Actor, ApiError> {
    if se.is_admin() || se.is_service {
        Ok(actor(se))
    } else {
        Err(ApiError::forbidden("Solo un administrador puede mover las fases del proyecto"))
    }
}

// ── Acceso a datos ──────────────────────────────────────────────────────────────────────────
async fn cargar(st: &AppState, id: &str) -> Result<Option<Value>, ApiError> {
    Ok(fetch_json_opt(&st.pool, r#"SELECT to_jsonb(p) FROM "ProyectoFase" p WHERE p."solucionId" = $1"#, &[B::T(id.to_string())]).await?)
}

async fn cargar_iniciado(st: &AppState, id: &str) -> Result<Value, ApiError> {
    cargar(st, id).await?.ok_or_else(|| ApiError::bad_request("Este proyecto todavía no tiene el motor de fases iniciado"))
}

fn exigir_en_curso(est: &Value) -> Result<(), ApiError> {
    if est["estado"] == "EN_CURSO" {
        Ok(())
    } else {
        Err(ApiError::bad_request("El proyecto ya está cerrado: no se pueden mover sus fases"))
    }
}

async fn ahora(st: &AppState) -> String {
    fetch_text_opt(&st.pool, r#"SELECT to_char(NOW() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#, &[])
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

async fn historial(st: &AppState, sol: &str, fase: &str, accion: &str, a: &Actor, nota: Option<&str>) {
    let r = exec(
        &st.pool,
        r#"INSERT INTO "ProyectoFaseHistorial" (id, "solucionId", fase, accion, "usuarioId", "usuarioNombre", nota, "createdAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, NOW())"#,
        &[
            B::T(new_id()),
            B::T(sol.into()),
            B::T(fase.into()),
            B::T(accion.into()),
            B::OT(a.id.clone()),
            B::T(a.nombre.clone()),
            B::OT(nota.map(String::from)),
        ],
    )
    .await;
    if let Err(e) = r {
        tracing::error!("historial de fases: {e}");
    }
}

pub(crate) async fn notificar_admins(st: &AppState, sol: &str, titulo: &str, mensaje: &str) {
    let r = exec(
        &st.pool,
        r#"INSERT INTO "Notification" (id, "userId", type, title, message, link, read, "createdAt")
           SELECT gen_random_uuid()::text, u.id, 'info', $1, $2, $3, false, NOW() FROM "User" u WHERE u.role::text IN ('ADMIN', 'SUPERADMIN')"#,
        &[B::T(titulo.into()), B::T(mensaje.into()), B::T(format!("/oficina?view=proyectos&p={sol}"))],
    )
    .await;
    if let Err(e) = r {
        tracing::error!("notificación de fases: {e}");
    }
}

/// Las actividades creadas del proyecto con el estado de su tarea del Backlog.
async fn filas_actividades(st: &AppState, sol: &str) -> Vec<Value> {
    match fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('fase', fa.fase, 'clave', fa.clave, 'backlogItemId', fa."backlogItemId", 'status', bi.status)), '[]'::jsonb)
             FROM "FaseActividad" fa LEFT JOIN "BacklogItem" bi ON bi.id = fa."backlogItemId" WHERE fa."solucionId" = $1"#,
        &[B::T(sol.into())],
    )
    .await
    {
        Ok(Value::Array(a)) => a,
        _ => vec![],
    }
}

/// Dónde deja su resultado una actividad: un documento de la fase o la clave del artefacto, según cómo se verifica su entregable.
fn destino_actividad(plantilla: &str, fase: &str, act: &Value) -> Option<String> {
    let e = entregable_de_actividad(plantilla, fase, act)?;
    let r = requeridos_de_fase(plantilla, fase).into_iter().find(|r| r["clave"] == e.as_str())?;
    match r["verifica"]["tipo"].as_str()? {
        "ficha_cliente" => Some("ficha".into()),
        "documento" => r["verifica"]["clave"].as_str().map(String::from),
        "documento_fase" => Some("documento".into()),
        _ => None,
    }
}

/// Se aceptó un resultado (una nota de la fase o una propuesta sobre un artefacto): las actividades en curso, trabajadas en una sesión de IA,
/// cuyo resultado va a ese destino quedan hechas.
pub(crate) async fn salida_aceptada(st: &AppState, sol: &str, destino: &str) {
    let Some(est) = cargar(st, sol).await.ok().flatten() else { return };
    let def = &est["definicion"];
    let plantilla = est["plantilla"].as_str().unwrap_or_default();
    for f in lista(def) {
        let fase = f["clave"].as_str().unwrap_or_default();
        for act in f["actividades"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            if destino_actividad(plantilla, fase, act).as_deref() != Some(destino) {
                continue;
            }
            let _ = exec(
                &st.pool,
                r#"UPDATE "BacklogItem" SET status = 'DONE', "updatedAt" = NOW()
                    WHERE id = (SELECT "backlogItemId" FROM "FaseActividad" WHERE "solucionId" = $1 AND fase = $2 AND clave = $3) AND status = 'IN_PROGRESS'
                      AND EXISTS (SELECT 1 FROM "ProyectoSesion" WHERE "solucionId" = $1 AND "faseClave" = $2 AND "actividadClave" = $3)"#,
                &[B::T(sol.into()), B::T(fase.into()), B::T(act["clave"].as_str().unwrap_or_default().into())],
            )
            .await;
        }
    }
}

/// Al cerrar la sesión de una actividad: si la actividad produce un resultado que hay que aceptar (nota o artefacto), queda en curso hasta que se acepte; si no, queda hecha.
pub(super) async fn cerrar_actividad_de_sesion(st: &AppState, sol: &str, fase: &str, clave: &str) {
    if let Some(est) = cargar(st, sol).await.ok().flatten() {
        let def = &est["definicion"];
        let act = indice(def, fase).and_then(|i| lista(def)[i]["actividades"].as_array().and_then(|a| a.iter().find(|x| x["clave"] == clave).cloned()));
        if let Some(act) = act {
            if destino_actividad(est["plantilla"].as_str().unwrap_or_default(), fase, &act).is_some() {
                return;
            }
        }
    }
    let _ = exec(
        &st.pool,
        r#"UPDATE "BacklogItem" SET status = 'DONE', "updatedAt" = NOW()
            WHERE id = (SELECT "backlogItemId" FROM "FaseActividad" WHERE "solucionId" = $1 AND fase = $2 AND clave = $3) AND status NOT IN ('DONE', 'CANCELLED')"#,
        &[B::T(sol.into()), B::T(fase.into()), B::T(clave.into())],
    )
    .await;
}

pub(super) async fn empezar_actividad_de_sesion(st: &AppState, sol: &str, fase: &str, clave: &str) {
    let _ = exec(
        &st.pool,
        r#"UPDATE "BacklogItem" SET status = 'IN_PROGRESS', "updatedAt" = NOW()
            WHERE id = (SELECT "backlogItemId" FROM "FaseActividad" WHERE "solucionId" = $1 AND fase = $2 AND clave = $3) AND status = 'BACKLOG'"#,
        &[B::T(sol.into()), B::T(fase.into()), B::T(clave.into())],
    )
    .await;
}

/// Marca una actividad como hecha (o la reabre). Con una evidencia (enlace) y un entregable manual ligado a la actividad, el entregable también queda marcado.
async fn actividad(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let a = exigir_puede(&se)?;
    let est = cargar_iniciado(&st, &id).await?;
    let fase = s_no_vacio(&body, "fase").ok_or_else(|| ApiError::bad_request("Falta la fase"))?;
    let clave = s_no_vacio(&body, "clave").ok_or_else(|| ApiError::bad_request("Falta la actividad"))?;
    let reabrir = s(&body, "accion").as_deref() == Some("reabrir");
    let item = fetch_text_opt(&st.pool, r#"SELECT "backlogItemId" FROM "FaseActividad" WHERE "solucionId" = $1 AND fase = $2 AND clave = $3"#, &[B::T(id.clone()), B::T(fase.clone()), B::T(clave.clone())])
        .await?
        .ok_or_else(|| ApiError::bad_request("Esa actividad todavía no se ha creado en el Backlog"))?;
    let sql = if reabrir { r#"UPDATE "BacklogItem" SET status = 'BACKLOG', "updatedAt" = NOW() WHERE id = $1"# } else { r#"UPDATE "BacklogItem" SET status = 'DONE', "updatedAt" = NOW() WHERE id = $1"# };
    exec(&st.pool, sql, &[B::T(item)]).await?;
    let mut entregable_marcado = false;
    let def = &est["definicion"];
    let plantilla = est["plantilla"].as_str().unwrap_or_default();
    let ent = indice(def, &fase)
        .and_then(|i| lista(def)[i]["actividades"].as_array().and_then(|acts| acts.iter().find(|x| x["clave"] == clave.as_str()).cloned()))
        .and_then(|act| entregable_de_actividad(plantilla, &fase, &act));
    if !reabrir {
        if let Some(ev) = s_no_vacio(&body, "evidencia").filter(|e| e.starts_with("http://") || e.starts_with("https://")) {
            if let Some(e) = ent {
                entregable_marcado = marcar_entregable(&st, &id, &fase, &e, &a.nombre, ev).await.is_ok();
            }
        }
    } else if let Some(e) = ent {
        // La actividad y su entregable son lo mismo: al reabrir la actividad, un entregable manual que estaba marcado deja de estarlo
        if est["faseActual"].as_str() == Some(fase.as_str()) && est["entregables"][fase.as_str()][e.as_str()]["ok"] == true {
            let mut todos = est["entregables"].clone();
            todos[fase.as_str()][e.as_str()] = json!({ "ok": false, "por": null, "en": null, "evidencia": est["entregables"][fase.as_str()][e.as_str()]["evidencia"] });
            let _ = exec(&st.pool, r#"UPDATE "ProyectoFase" SET entregables = $2, "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(id.clone()), B::J(todos)]).await;
        }
    }
    Ok(Json(json!({ "ok": true, "entregableMarcado": entregable_marcado })))
}

/// Crea en el Backlog las tareas de la fase (una vez: la tabla `FaseActividad` lo garantiza).
/// Entregable que una actividad ayuda a cumplir: el de su copia congelada o, si no lo trae, el de la plantilla vigente.
fn entregable_de_actividad(plantilla: &str, fase: &str, act: &Value) -> Option<String> {
    let propio = act["entregable"].as_str().filter(|e| !e.is_empty()).map(String::from);
    propio.or_else(|| {
        let k = act["clave"].as_str()?;
        lista(plantilla_por_codigo(plantilla))
            .iter()
            .find(|f| f["clave"] == fase)
            .and_then(|f| f["actividades"].as_array())
            .and_then(|a| a.iter().find(|x| x["clave"] == k))
            .and_then(|x| x["entregable"].as_str())
            .filter(|e| !e.is_empty())
            .map(String::from)
    })
}

/// Título y descripción con los que se crea la tarea del Backlog de una actividad de fase. También sirve para reconocer, al editar la plantilla,
/// las tareas que nadie ha tocado (su texto sigue siendo exactamente el generado).
pub(super) fn texto_tarea(f: &Value, act: &Value) -> (String, String) {
    let prefijo = format!("[Fase {} · {}]", f["numero"], f["nombre"].as_str().unwrap_or_default());
    let quien = if act["tipo"] == "AGENTE" { "Actividad para un agente: se ejecuta desde Oficina, en el Motor." } else { "Actividad humana: la realiza una persona del equipo." };
    (format!("{prefijo} {}", act["titulo"].as_str().unwrap_or_default()), format!("{}\n\n{quien}", act["descripcion"].as_str().unwrap_or_default()))
}

async fn crear_actividades(st: &AppState, sol: &str, def: &Value, idx: usize) {
    let Some(f) = lista(def).get(idx) else { return };
    let fase = f["clave"].as_str().unwrap_or_default();
    for act in f["actividades"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let clave = act["clave"].as_str().unwrap_or_default();
        let item_id = new_id();
        let reservada = exec(
            &st.pool,
            r#"INSERT INTO "FaseActividad" (id, "solucionId", fase, clave, "backlogItemId", "createdAt") VALUES ($1, $2, $3, $4, $5, NOW())
               ON CONFLICT ("solucionId", fase, clave) DO NOTHING"#,
            &[B::T(new_id()), B::T(sol.into()), B::T(fase.into()), B::T(clave.into()), B::T(item_id.clone())],
        )
        .await;
        match reservada {
            Ok(0) => continue,
            Ok(_) => {}
            Err(e) => {
                tracing::error!("actividad de fase: {e}");
                continue;
            }
        }
        let area = fetch_text_opt(&st.pool, r#"SELECT id FROM "Area" WHERE name = $1"#, &[B::T(act["area"].as_str().unwrap_or_default().into())])
            .await
            .ok()
            .flatten();
        let (titulo_tarea, descripcion) = texto_tarea(f, act);
        let r = exec(
            &st.pool,
            r#"INSERT INTO "BacklogItem" (id, title, description, type, priority, status, "solucionId", "areaId", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, 'BACKLOG', $6, $7, NOW(), NOW())"#,
            &[
                B::T(item_id),
                B::T(titulo_tarea),
                B::T(descripcion),
                B::T(act["backlogType"].as_str().unwrap_or("TASK").into()),
                B::T(act["prioridad"].as_str().unwrap_or("MEDIUM").into()),
                B::T(sol.into()),
                B::OT(area),
            ],
        )
        .await;
        if let Err(e) = r {
            tracing::error!("tarea de fase: {e}");
            let _ = exec(&st.pool, r#"DELETE FROM "FaseActividad" WHERE "solucionId" = $1 AND fase = $2 AND clave = $3"#, &[B::T(sol.into()), B::T(fase.into()), B::T(clave.into())]).await;
        } else if act["entregable"] == "lead_registrado" {
            let _ = exec(
                &st.pool,
                r#"UPDATE "BacklogItem" SET status = 'DONE', "updatedAt" = NOW() WHERE id = (SELECT "backlogItemId" FROM "FaseActividad" WHERE "solucionId" = $1 AND fase = $2 AND clave = $3)
                   AND EXISTS (SELECT 1 FROM "Solucion" WHERE id = $1 AND "leadId" IS NOT NULL)"#,
                &[B::T(sol.into()), B::T(fase.into()), B::T(clave.into())],
            )
            .await;
        }
    }
}

/// Crea las tareas que falten en la fase en la que va el proyecto (las actividades nuevas de la plantilla); las fases ya cerradas no se tocan.
pub(super) async fn crear_actividades_de_fase_actual(st: &AppState, sol: &str, def: &Value, fase_actual: &str) {
    if let Some(i) = indice(def, fase_actual) {
        crear_actividades(st, sol, def, i).await;
    }
}

/// Pone el estado del lead que corresponde a una fase de preventa (nunca toca un lead con resultado).
async fn poner_estado_lead(st: &AppState, lead: &str, status: &str, a: &Actor) {
    let n = exec(
        &st.pool,
        r#"UPDATE "Lead" SET status = $2::text::"LeadStatus", "updatedAt" = NOW() WHERE id = $1 AND status::text <> $2::text AND status::text <> 'RESULT'"#,
        &[B::T(lead.into()), B::T(status.into())],
    )
    .await;
    if matches!(n, Ok(x) if x > 0) {
        if let Some(uid) = &a.id {
            log_activity(&st.pool, "STATUS_CHANGED", &format!("cambió el estado del lead a {status} (motor de fases)"), "lead", lead, Some(uid), Some(lead)).await;
        }
    }
}

async fn lead_de(st: &AppState, sol: &str) -> Result<Option<String>, ApiError> {
    Ok(fetch_text_opt(&st.pool, r#"SELECT "leadId" FROM "Solucion" WHERE id = $1"#, &[B::T(sol.into())]).await?)
}

/// Mueve el proyecto a otra fase: estado, historial, tareas y, en preventa, el estado del lead.
async fn mover(st: &AppState, sol: &str, def: &Value, destino: usize, accion: &str, a: &Actor, nota: Option<&str>) -> Result<(), ApiError> {
    let clave = clave_de(def, destino);
    exec(&st.pool, r#"UPDATE "ProyectoFase" SET "faseActual" = $2, "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(sol.into()), B::T(clave.clone())]).await?;
    historial(st, sol, &clave, accion, a, nota).await;
    crear_actividades(st, sol, def, destino).await;
    if es_preventa(def, destino) {
        if let (Some(lead), Some(ls)) = (lead_de(st, sol).await?, lista(def)[destino]["leadStatus"].as_str()) {
            poner_estado_lead(st, &lead, ls, a).await;
        }
    }
    Ok(())
}

// ── Conversión de la venta ──────────────────────────────────────────────────────────────────
/// La preventa se vuelve proyecto sobre la MISMA Solución. `tocar_lead`: la puerta fija el
/// resultado en el lead; si la venta se marcó desde el lead, el lead ya está como lo dejó la persona.
async fn confirmar_venta(st: &AppState, sol: &str, def: &Value, a: &Actor, nota: Option<&str>, tocar_lead: bool) -> Result<(), ApiError> {
    let lead = lead_de(st, sol).await?.ok_or_else(|| ApiError::bad_request("La solución no está ligada a un lead: no hay venta que confirmar"))?;

    // 1. El PRD de preventa queda guardado como una versión antes de que el proyecto lo reescriba.
    let prd = fetch_text_opt(&st.pool, r#"SELECT prd FROM "Solucion" WHERE id = $1"#, &[B::T(sol.into())]).await?;
    if let Some(p) = prd.filter(|p| !p.trim().is_empty()) {
        exec(
            &st.pool,
            r#"INSERT INTO "SolucionPrdVersion" (id, "solucionId", version, contenido, motivo, "usuarioId", "createdAt")
               SELECT $1, $2, COALESCE(MAX(version), 0) + 1, $3, 'PRD de preventa, guardado al confirmar la venta', $4, NOW()
                 FROM "SolucionPrdVersion" WHERE "solucionId" = $2"#,
            &[B::T(new_id()), B::T(sol.into()), B::T(p), B::OT(a.id.clone())],
        )
        .await?;
    }

    // 2. Lead ganado y Solución convertida en proyecto (mismo registro, mismo repositorio).
    let empresa = fetch_text_opt(&st.pool, r#"SELECT "companyName" FROM "Lead" WHERE id = $1"#, &[B::T(lead.clone())]).await?.unwrap_or_default();
    if tocar_lead {
        exec(
            &st.pool,
            r#"UPDATE "Lead" SET status = 'RESULT', outcome = 'WON', "lostReason" = NULL, "solucionAsociada" = 'Project', "updatedAt" = NOW() WHERE id = $1"#,
            &[B::T(lead.clone())],
        )
        .await?;
        exec(
            &st.pool,
            r#"UPDATE "Solucion" SET nombre = $2, tipo = 'PROJECT', "updatedAt" = NOW() WHERE id = $1"#,
            &[B::T(sol.into()), B::T(format!("{empresa} — Project"))],
        )
        .await?;
    }

    // 3. Los sprints que ya existían se marcan como hechos en preventa (para ver cuánto costó vender).
    exec(
        &st.pool,
        r#"UPDATE "Sprint" SET metadata = COALESCE(metadata, '{}'::jsonb) || '{"origen":"PREVENTA"}'::jsonb
            WHERE ("solucionId" = $1 OR "epicId" IN (SELECT id FROM "Epic" WHERE "solucionId" = $1))
              AND COALESCE(metadata->>'origen', '') = ''"#,
        &[B::T(sol.into())],
    )
    .await?;

    // 4. A la fase de arranque, con sus tareas.
    let destino = indice(def, FASE_ARRANQUE).ok_or_else(|| ApiError::internal("La plantilla no tiene fase de arranque"))?;
    mover(st, sol, def, destino, "VENTA_CONFIRMADA", a, nota).await?;
    if let Some(uid) = &a.id {
        log_activity(&st.pool, "STATUS_CHANGED", &format!("confirmó la venta de {empresa}: el proyecto pasa a ejecución"), "lead", &lead, Some(uid), Some(&lead)).await;
    }
    notificar_admins(st, sol, "Venta confirmada", &format!("{empresa}: la preventa pasó a proyecto y arrancó la fase de Arranque.")).await;
    Ok(())
}

async fn cerrar_perdida(st: &AppState, sol: &str, a: &Actor, motivo: &str, tocar_lead: bool) -> Result<(), ApiError> {
    let lead = lead_de(st, sol).await?;
    if let (true, Some(l)) = (tocar_lead, &lead) {
        exec(&st.pool, r#"UPDATE "Lead" SET status = 'RESULT', outcome = 'LOST', "lostReason" = $2, "updatedAt" = NOW() WHERE id = $1"#, &[B::T(l.clone()), B::T(motivo.into())]).await?;
    }
    exec(&st.pool, r#"UPDATE "ProyectoFase" SET estado = 'CERRADO_PERDIDO', "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(sol.into())]).await?;
    let fase = fetch_text_opt(&st.pool, r#"SELECT "faseActual" FROM "ProyectoFase" WHERE "solucionId" = $1"#, &[B::T(sol.into())]).await?.unwrap_or_default();
    historial(st, sol, &fase, "VENTA_PERDIDA", a, Some(motivo)).await;
    if let (Some(uid), Some(l)) = (&a.id, &lead) {
        log_activity(&st.pool, "STATUS_CHANGED", "cerró el lead como perdido", "lead", l, Some(uid), Some(l)).await;
    }
    notificar_admins(st, sol, "Oportunidad perdida", motivo).await;
    Ok(())
}

/// Lo llama `leads.rs` después de guardar un lead: si el proyecto tiene motor de fases, la fase
/// sigue al estado del lead. Nunca falla hacia afuera.
pub async fn tras_actualizar_lead(st: &AppState, lead_id: &str, a_id: &str, a_nombre: &str) {
    if let Err(e) = sincronizar_desde_lead(st, lead_id, a_id, a_nombre).await {
        tracing::error!("sincronizar fases desde el lead: {}", e.1);
    }
}

async fn sincronizar_desde_lead(st: &AppState, lead_id: &str, a_id: &str, a_nombre: &str) -> Result<(), ApiError> {
    let sol = proyecto_para_lead(st, lead_id, a_id, a_nombre).await?;
    let Some(est) = cargar(st, &sol).await? else { return Ok(()) };
    if est["estado"] != "EN_CURSO" {
        return Ok(());
    }
    let def = &est["definicion"];
    let actual = est["faseActual"].as_str().unwrap_or_default();
    let Some(cur) = indice(def, actual) else { return Ok(()) };
    if !es_preventa(def, cur) {
        return Ok(());
    }
    let Some(lead) = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('status', status::text, 'outcome', outcome) FROM "Lead" WHERE id = $1"#, &[B::T(lead_id.into())]).await? else { return Ok(()) };
    let a = Actor { id: (!a_id.is_empty()).then(|| a_id.to_string()), nombre: if a_nombre.is_empty() { "Sistema".into() } else { a_nombre.into() }, super_admin: false };
    match destino_de_lead(def, lead["status"].as_str().unwrap_or_default(), lead["outcome"].as_str()) {
        Destino::Fase(clave) if clave != actual => {
            if let Some(i) = indice(def, &clave) {
                mover(st, &sol, def, i, "SINCRONIZADO", &a, Some("Cambio hecho desde el lead")).await?;
            }
        }
        Destino::Ganado => confirmar_venta(st, &sol, def, &a, Some("Marcado como ganado desde el lead"), false).await?,
        Destino::Perdido => {
            let motivo = fetch_text_opt(&st.pool, r#"SELECT "lostReason" FROM "Lead" WHERE id = $1"#, &[B::T(lead_id.into())]).await?.unwrap_or_default();
            cerrar_perdida(st, &sol, &a, &motivo, false).await?;
        }
        _ => {}
    }
    Ok(())
}

// ── Rutas ───────────────────────────────────────────────────────────────────────────────────
async fn obtener(State(st): State<AppState>, se: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let sol = fetch_json_opt(
        &st.pool,
        r#"SELECT jsonb_build_object('id', id, 'nombre', nombre, 'tipo', tipo, 'leadId', "leadId") FROM "Solucion" WHERE id = $1"#,
        &[B::T(id.clone())],
    )
    .await?
    .ok_or_else(|| ApiError::not_found("Proyecto no encontrado"))?;
    let lead = match sol["leadId"].as_str() {
        Some(l) => {
            fetch_json_opt(
                &st.pool,
                r#"SELECT jsonb_build_object('id', id, 'companyName', "companyName", 'status', status::text, 'outcome', outcome, 'lostReason', "lostReason") FROM "Lead" WHERE id = $1"#,
                &[B::T(l.into())],
            )
            .await?
        }
        None => None,
    }
    .unwrap_or(Value::Null);
    let puede = se.is_admin() || se.is_service;
    let mut ctx = contexto_recursos(&st, &id, sol["leadId"].as_str()).await?;
    let tipo = sol["tipo"].as_str().unwrap_or("PROJECT").to_string();
    let naturaleza = naturaleza_de_tipo(&tipo);

    let Some(est) = cargar(&st, &id).await? else {
        let previo: &Value = plantilla_de_tipo(&tipo);
        ctx["plantilla"] = previo["codigo"].clone();
        let sugerida = if naturaleza == "INTERNO" {
            clave_de(previo, 0)
        } else {
            match lead["status"].as_str() {
                Some(ls) => match destino_de_lead(previo, ls, lead["outcome"].as_str()) {
                    Destino::Fase(c) => c,
                    Destino::Ganado | Destino::Ninguno | Destino::Perdido => FASE_ARRANQUE.to_string(),
                },
                None => FASE_ARRANQUE.to_string(),
            }
        };
        // Vista previa: las 12 fases tal como serían, todas pendientes, para poder verlas antes de iniciar.
        let mut previa = vista_fases(previo, &sugerida, "EN_CURSO", &criterios_vacios(previo), &[], &ctx);
        for f in previa.iter_mut() {
            f["estado"] = json!("PENDIENTE");
        }
        return Ok(Json(json!({
            "iniciado": false, "solucion": sol, "lead": lead, "puedeAprobar": puede, "faseSugerida": sugerida, "fases": previa,
            "naturaleza": naturaleza,
            "plantilla": { "codigo": previo["codigo"], "nombre": previo["nombre"], "descripcion": previo["descripcion"], "fases": lista(previo).len() },
        })));
    };

    let def = &est["definicion"];
    ctx["plantilla"] = est["plantilla"].clone();
    ctx["manuales"] = est["entregables"].clone();
    let acts = match fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(jsonb_build_object('fase', fa.fase, 'clave', fa.clave, 'backlogItemId', fa."backlogItemId", 'taskCode', bi."taskCode",
                  'status', bi.status, 'assigneeName', bi."assigneeName")), '[]'::jsonb)
             FROM "FaseActividad" fa LEFT JOIN "BacklogItem" bi ON bi.id = fa."backlogItemId" WHERE fa."solucionId" = $1"#,
        &[B::T(id.clone())],
    )
    .await?
    {
        Value::Array(a) => a,
        _ => vec![],
    };
    ctx["actividades"] = Value::Array(acts.clone());
    let hist = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(to_jsonb(h) ORDER BY h."createdAt" DESC), '[]'::jsonb)
             FROM (SELECT fase, accion, "usuarioNombre", nota, "createdAt" FROM "ProyectoFaseHistorial" WHERE "solucionId" = $1 ORDER BY "createdAt" DESC LIMIT 40) h"#,
        &[B::T(id.clone())],
    )
    .await?;
    let actual = est["faseActual"].as_str().unwrap_or_default();
    let estado = est["estado"].as_str().unwrap_or("EN_CURSO");
    Ok(Json(json!({
        "iniciado": true, "naturaleza": naturaleza, "solucion": sol, "lead": lead, "puedeAprobar": puede, "esSuperadmin": se.role == "SUPERADMIN",
        "plantilla": { "codigo": def["codigo"], "nombre": def["nombre"], "version": def["version"] },
        "estado": estado, "faseActual": actual,
        "fases": vista_fases(def, actual, estado, &est["criterios"], &acts, &ctx),
        "historial": hist,
        "ventaConfirmada": indice(def, actual).map(|i| !es_preventa(def, i)).unwrap_or(false),
    })))
}

/// Inicia el motor de una Solución en la fase que corresponde al estado de su lead. Devuelve la fase.
async fn iniciar_para(st: &AppState, id: &str, a: &Actor, elegida: Option<&str>) -> Result<String, ApiError> {
    let tipo = fetch_text_opt(&st.pool, r#"SELECT tipo FROM "Solucion" WHERE id = $1"#, &[B::T(id.to_string())]).await?.ok_or_else(|| ApiError::not_found("Proyecto no encontrado"))?;
    let def: &Value = plantilla_de_tipo(&tipo);
    validar_plantilla(def).map_err(|e| ApiError::internal(format!("Plantilla inválida: {e}")))?;
    let interno = naturaleza_de_tipo(&tipo) == "INTERNO";
    // Lo interno no tiene lead ni venta: el ciclo arranca en su primera fase.
    let lead_id = if interno { None } else { lead_de(st, id).await? };
    // Sin lead no hay preventa: el proyecto arranca en la fase de arranque.
    let mut estado_lead: Option<(String, Option<String>)> = None;
    let (mut fase, mut estado) = match &lead_id {
        None if interno => (clave_de(def, 0), "EN_CURSO"),
        None => (FASE_ARRANQUE.to_string(), "EN_CURSO"),
        Some(l) => {
            let lead = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('status', status::text, 'outcome', outcome) FROM "Lead" WHERE id = $1"#, &[B::T(l.clone())])
                .await?
                .unwrap_or(Value::Null);
            estado_lead = Some((lead["status"].as_str().unwrap_or("NEW").to_string(), lead["outcome"].as_str().map(String::from)));
            match destino_de_lead(def, lead["status"].as_str().unwrap_or("NEW"), lead["outcome"].as_str()) {
                Destino::Fase(c) => (c, "EN_CURSO"),
                Destino::Ganado => (FASE_ARRANQUE.to_string(), "EN_CURSO"),
                Destino::Perdido => ("negociacion".to_string(), "CERRADO_PERDIDO"),
                Destino::Ninguno => ("negociacion".to_string(), "EN_CURSO"),
            }
        }
    };
    // Fase elegida por una persona (por ejemplo, un proyecto que ya venía avanzado): debe ser coherente con el lead.
    if let Some(clave) = elegida.filter(|c| !c.is_empty()) {
        let i = indice(def, clave).ok_or_else(|| ApiError::bad_request("Esa fase no existe"))?;
        if estado != "EN_CURSO" {
            return Err(ApiError::bad_request("El lead está perdido: el proyecto no se puede iniciar en otra fase"));
        }
        let ganado = matches!(&estado_lead, Some((s, Some(o))) if s == "RESULT" && o == "WON");
        let cerrado = matches!(&estado_lead, Some((s, _)) if s == "RESULT");
        if es_preventa(def, i) && cerrado {
            return Err(ApiError::bad_request("El lead ya tiene resultado: no se puede volver a la preventa"));
        }
        if !es_preventa(def, i) && estado_lead.is_some() && !ganado {
            return Err(ApiError::bad_request("La venta aún no está confirmada: solo se puede iniciar en una fase de preventa"));
        }
        fase = clave.to_string();
        estado = "EN_CURSO";
    }
    let n = exec(
        &st.pool,
        r#"INSERT INTO "ProyectoFase" ("solucionId", plantilla, definicion, "faseActual", estado, criterios, "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW()) ON CONFLICT ("solucionId") DO NOTHING"#,
        &[B::T(id.to_string()), B::T(def["codigo"].as_str().unwrap_or_default().into()), B::J(def.clone()), B::T(fase.clone()), B::T(estado.into()), B::J(criterios_vacios(def))],
    )
    .await?;
    if n == 0 {
        return Err(ApiError::bad_request("Este proyecto ya tiene el motor de fases iniciado"));
    }
    historial(st, id, &fase, "INICIO", a, Some(if elegida.is_some() { "Motor de fases iniciado en una fase elegida" } else { "Motor de fases iniciado" })).await;
    if let Some(i) = indice(def, &fase) {
        if estado == "EN_CURSO" {
            crear_actividades(st, id, def, i).await;
            if es_preventa(def, i) {
                if let (Some(l), Some(ls)) = (&lead_id, def["fases"][i]["leadStatus"].as_str()) {
                    poner_estado_lead(st, l, ls, a).await;
                }
            }
        }
    }
    Ok(fase)
}

/// Cambia el tipo de una Solución. Si eso cambia su naturaleza (comercial ↔ interno) y el motor ya está iniciado, hay que reiniciarlo con la plantilla de la otra
/// naturaleza: sin `reiniciar: true` solo se avisa de lo que se perdería; con él, primero se guarda un respaldo de su estado, y si el reinicio falla se deja todo como estaba.
/// Las tareas del Backlog y los archivos no se tocan.
async fn cambiar_tipo(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    if !(se.is_admin() || se.is_service) {
        return Err(ApiError::forbidden("Solo un administrador cambia el tipo de un proyecto"));
    }
    let a = actor(&se);
    let nuevo = s_no_vacio(&body, "tipo").unwrap_or_default();
    if fetch_text_opt(&st.pool, r#"SELECT clave FROM "TipoProyecto" WHERE clave = $1 AND activo"#, &[B::T(nuevo.clone())]).await?.is_none() {
        return Err(ApiError::bad_request("Tipo no válido o desactivado: elige uno de la lista de tipos de proyecto"));
    }
    let actual = fetch_text_opt(&st.pool, r#"SELECT tipo FROM "Solucion" WHERE id = $1"#, &[B::T(id.clone())]).await?.ok_or_else(|| ApiError::not_found("Proyecto no encontrado"))?;
    if actual == nuevo {
        return Ok(Json(json!({ "ok": true, "sinCambio": true })));
    }
    let cambia = naturaleza_de_tipo(&actual) != naturaleza_de_tipo(&nuevo);
    let previo = cargar(&st, &id).await?;
    if cambia {
        if let Some(p) = &previo {
            if body["reiniciar"] != true {
                let (de, a_nat) = (naturaleza_de_tipo(&actual).to_lowercase(), naturaleza_de_tipo(&nuevo).to_lowercase());
                return Ok(Json(json!({
                    "requiereConfirmacion": true,
                    "mensaje": format!(
                        "Pasar de {actual} a {nuevo} cambia la plantilla de fases (de {de} a {a_nat}). El motor se reinicia con la plantilla nueva: se pierden las marcas de criterios y los entregables manuales de las fases actuales (se guarda un respaldo). Las tareas del Backlog y los archivos no se tocan. ¿Continuar?"
                    ),
                    "faseActual": p["faseActual"],
                })));
            }
        }
    }
    let mut respaldo = String::new();
    if cambia {
        if let Some(p) = &previo {
            // Respaldo ANTES de tocar nada: si no se puede guardar, no se cambia.
            respaldo = new_id();
            exec(
                &st.pool,
                r#"INSERT INTO "ProyectoFaseRespaldo" (id, "solucionId", motivo, datos) VALUES ($1, $2, $3, $4)"#,
                &[B::T(respaldo.clone()), B::T(id.clone()), B::T(format!("Cambio de tipo de {actual} a {nuevo}")), B::J(p.clone())],
            )
            .await?;
        }
    }
    exec(&st.pool, r#"UPDATE "Solucion" SET tipo = $2, "updatedAt" = NOW() WHERE id = $1"#, &[B::T(id.clone()), B::T(nuevo.clone())]).await?;
    if let (true, Some(p)) = (cambia, &previo) {
        exec(&st.pool, r#"DELETE FROM "ProyectoFase" WHERE "solucionId" = $1"#, &[B::T(id.clone())]).await?;
        historial(&st, &id, p["faseActual"].as_str().unwrap_or_default(), "CAMBIO_TIPO", &a, Some(&format!("Tipo cambiado de {actual} a {nuevo}: el motor se reinició con la plantilla nueva. Respaldo guardado (id {respaldo})."))).await;
        if let Err(e) = iniciar_para(&st, &id, &a, None).await {
            // Si no se pudo reiniciar, todo vuelve a como estaba.
            let _ = exec(&st.pool, r#"UPDATE "Solucion" SET tipo = $2 WHERE id = $1"#, &[B::T(id.clone()), B::T(actual.clone())]).await;
            let _ = exec(&st.pool, r#"DELETE FROM "ProyectoFase" WHERE "solucionId" = $1"#, &[B::T(id.clone())]).await;
            let entregables = if p["entregables"].is_null() { json!({}) } else { p["entregables"].clone() };
            let _ = exec(
                &st.pool,
                r#"INSERT INTO "ProyectoFase" ("solucionId", plantilla, definicion, "faseActual", estado, criterios, entregables, "createdAt", "updatedAt") VALUES ($1, $2, $3, $4, $5, $6, $7, NOW(), NOW())"#,
                &[B::T(id.clone()), B::T(p["plantilla"].as_str().unwrap_or_default().into()), B::J(p["definicion"].clone()), B::T(p["faseActual"].as_str().unwrap_or_default().into()), B::T(p["estado"].as_str().unwrap_or("EN_CURSO").into()), B::J(p["criterios"].clone()), B::J(entregables)],
            )
            .await;
            return Err(e);
        }
    }
    Ok(Json(json!({ "ok": true, "tipo": nuevo, "naturaleza": naturaleza_de_tipo(&nuevo), "reiniciado": cambia && previo.is_some(), "respaldo": (!respaldo.is_empty()).then_some(respaldo) })))
}

async fn iniciar(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let a = exigir_puede(&se)?;
    let fase = iniciar_para(&st, &id, &a, s_no_vacio(&body, "fase").as_deref()).await?;
    Ok(Json(json!({ "ok": true, "faseActual": fase })))
}

/// Inicia el motor de una Solución interna (sin lead) en su primera fase. Lo usa «Nueva iniciativa».
pub async fn iniciar_solucion(st: &AppState, sol: &str, a_id: &str, a_nombre: &str) -> Result<String, ApiError> {
    if cargar(st, sol).await?.is_some() {
        return Err(ApiError::bad_request("Este proyecto ya tiene el motor de fases iniciado"));
    }
    let a = Actor { id: (!a_id.is_empty()).then(|| a_id.to_string()), nombre: if a_nombre.is_empty() { "Sistema".into() } else { a_nombre.into() }, super_admin: false };
    iniciar_para(st, sol, &a, None).await
}

/// Toda oportunidad tiene su Solución: si el lead no la tiene, se crea (el nombre se ajusta cuando se elige la solución asociada).
pub async fn asegurar_solucion(st: &AppState, lead_id: &str) -> Result<String, ApiError> {
    exec(
        &st.pool,
        r#"INSERT INTO "Solucion" (id, nombre, descripcion, tipo, "valorEstimado", "leadId", "updatedAt")
           SELECT $1, l."companyName" || ' — ' || COALESCE(NULLIF(l."solucionAsociada", ''), 'Por definir'), l.scope,
                  CASE l."solucionAsociada" WHEN 'Demo' THEN 'DEMO' WHEN 'Partnership' THEN 'PARTNERSHIP' WHEN 'Products' THEN 'PRODUCT' WHEN 'Intern' THEN 'INTERN' ELSE 'PROJECT' END,
                  l."estimatedValue", l.id, NOW()
             FROM "Lead" l WHERE l.id = $2
           ON CONFLICT ("leadId") DO NOTHING"#,
        &[B::T(new_id()), B::T(lead_id.to_string())],
    )
    .await?;
    fetch_text_opt(&st.pool, r#"SELECT id FROM "Solucion" WHERE "leadId" = $1"#, &[B::T(lead_id.to_string())])
        .await?
        .ok_or_else(|| ApiError::not_found("Lead no encontrado"))
}

/// Deja al lead con su Solución y su motor de fases iniciado (no hace nada si ya los tiene). Devuelve el id de la Solución.
pub async fn proyecto_para_lead(st: &AppState, lead_id: &str, a_id: &str, a_nombre: &str) -> Result<String, ApiError> {
    let sol = asegurar_solucion(st, lead_id).await?;
    if cargar(st, &sol).await?.is_none() {
        let a = Actor { id: (!a_id.is_empty()).then(|| a_id.to_string()), nombre: if a_nombre.is_empty() { "Sistema".into() } else { a_nombre.into() }, super_admin: false };
        iniciar_para(st, &sol, &a, None).await?;
    }
    Ok(sol)
}

async fn criterio(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let a = exigir_puede(&se)?;
    let fase = s(&body, "fase").unwrap_or_default();
    let j = body["indice"].as_u64().ok_or_else(|| ApiError::bad_request("Falta el número del criterio"))? as usize;
    let ok = body["ok"].as_bool().ok_or_else(|| ApiError::bad_request("Falta indicar si el criterio se cumple"))?;
    marcar_criterio(&st, &id, &a.nombre, &fase, j, ok).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Marca (o desmarca) un criterio de la puerta de la fase actual. Lo usan la pantalla (administradores) y la confirmación de una propuesta de la IA de una sesión.
pub(crate) async fn marcar_criterio(st: &AppState, id: &str, quien: &str, fase: &str, j: usize, ok: bool) -> Result<(), ApiError> {
    let est = cargar_iniciado(st, id).await?;
    exigir_en_curso(&est)?;
    let def = &est["definicion"];
    let actual = est["faseActual"].as_str().unwrap_or_default();
    if fase != actual {
        return Err(ApiError::bad_request("Solo se marcan los criterios de la fase actual"));
    }
    let cur = indice(def, actual).ok_or_else(|| ApiError::internal("Fase actual desconocida"))?;
    let total = criterios_fase(def, &est["criterios"], cur).len();
    if j >= total {
        return Err(ApiError::bad_request("Ese criterio no existe"));
    }
    // Se reconstruye la lista de la fase con su estado actual y se cambia solo el criterio pedido.
    let mut lista_c: Vec<Value> = criterios_fase(def, &est["criterios"], cur)
        .into_iter()
        .map(|c| json!({ "ok": c["ok"], "por": c["por"], "en": c["en"] }))
        .collect();
    lista_c[j] = if ok { json!({ "ok": true, "por": quien, "en": ahora(st).await }) } else { json!({ "ok": false, "por": null, "en": null }) };
    let mut todos = est["criterios"].clone();
    if !todos.is_object() {
        todos = json!({});
    }
    todos[actual] = Value::Array(lista_c);
    exec(&st.pool, r#"UPDATE "ProyectoFase" SET criterios = $2, "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(id.to_string()), B::J(todos)]).await?;
    Ok(())
}

/// El estado del motor de fases en texto, para el contexto de las sesiones de IA: es la fuente de verdad de en qué fase está el proyecto
/// (el Cronograma y otros artefactos pueden estar desactualizados).
/// Dónde está una fase dentro del proceso. Regla única: una fase solo conoce lo producido hasta ella (ella incluida); lo de fases
/// posteriores no existe todavía. La plantilla declara en `produce` en qué fase nace cada artefacto del hub (PRD, diseño, plan…).
pub(crate) struct Posicion {
    pub nombre: String,
    pub numero: usize,
    pub total: usize,
    pub posteriores: Vec<String>,
    idx: usize,
    produce: Value,
    def: Value,
    /// Fuentes con las que esta fase no trabaja aunque ya tengan texto (p. ej. la propuesta no se apoya en el PRD: el PRD sale de ella).
    sin: Vec<String>,
    /// Estados del lead (NEW, CONTACTED…) de las fases hasta esta, incluida.
    lead: Vec<String>,
    /// Estado del lead de la fase actual (vacío si no tiene).
    pub lead_actual: String,
}

impl Posicion {
    /// ¿La nota del lead de ese estado corresponde a esta fase o a una anterior? (RESULT cuenta solo después de la última fase con estado de lead).
    pub fn nota_lead(&self, estado: &str) -> bool {
        self.lead.iter().any(|e| e == estado)
    }

    /// ¿La plantilla dice que esta fase no trabaja con esa fuente?
    pub fn excluye(&self, fuente: &str) -> bool {
        self.sin.iter().any(|s| s == fuente)
    }

    /// ¿El artefacto ya existe en esta fase? Sin entrada en `produce` se considera de todas las fases.
    pub fn disponible(&self, fuente: &str) -> bool {
        if self.excluye(fuente) {
            return false;
        }
        match self.produce[fuente].as_str() {
            Some(c) => indice(&self.def, c).map(|i| i <= self.idx).unwrap_or(true),
            None => true,
        }
    }
}

/// Fuentes que la plantilla de fábrica deja fuera de una fase (`sinFuentes`).
fn fuentes_excluidas(codigo: &str, fase: &str) -> Vec<String> {
    let crudo = if codigo == "INICIATIVA_INTERNA" { PLANTILLA_INTERNA_JSON } else { PLANTILLA_JSON };
    let p: Value = serde_json::from_str(crudo).unwrap_or(Value::Null);
    indice(&p, fase)
        .and_then(|i| lista(&p)[i]["sinFuentes"].as_array().cloned())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

/// `fase` = la de la sesión o documento; si no se da, la actual del proyecto.
pub(crate) async fn posicion(st: &AppState, id: &str, fase: Option<&str>) -> Option<Posicion> {
    let est = cargar(st, id).await.ok().flatten()?;
    let def = est["definicion"].clone();
    let clave = fase.map(String::from).or_else(|| est["faseActual"].as_str().map(String::from))?;
    let idx = indice(&def, &clave)?;
    // Solo para lo que se hace dentro de la fase: una sesión libre del proyecto sigue viendo todo lo que existe
    let sin = if fase.is_some() { fuentes_excluidas(def["codigo"].as_str().unwrap_or(""), &clave) } else { vec![] };
    let produce = if def["produce"].is_object() {
        def["produce"].clone()
    } else {
        let crudo = if def["codigo"] == "INICIATIVA_INTERNA" { PLANTILLA_INTERNA_JSON } else { PLANTILLA_JSON };
        serde_json::from_str::<Value>(crudo).ok().map(|p| p["produce"].clone()).unwrap_or(Value::Null)
    };
    let fases = lista(&def);
    let posteriores = fases.iter().skip(idx + 1).filter_map(|f| f["clave"].as_str().map(String::from)).collect();
    let mut lead: Vec<String> = fases.iter().take(idx + 1).filter_map(|f| f["leadStatus"].as_str().filter(|x| !x.is_empty()).map(String::from)).collect();
    let ultima_con_lead = fases.iter().rposition(|f| f["leadStatus"].as_str().map(|x| !x.is_empty()).unwrap_or(false));
    if ultima_con_lead.map(|u| idx > u).unwrap_or(false) {
        lead.push("RESULT".into());
    }
    let nombre = fases[idx]["nombre"].as_str().unwrap_or("").to_string();
    let lead_actual = fases[idx]["leadStatus"].as_str().unwrap_or("").to_string();
    let total = fases.len();
    Some(Posicion { nombre, numero: idx + 1, total, posteriores, idx, produce, def, sin, lead, lead_actual })
}

pub(crate) async fn resumen_motor(st: &AppState, id: &str) -> Option<String> {
    let est = cargar(st, id).await.ok().flatten()?;
    let def = &est["definicion"];
    let actual = est["faseActual"].as_str()?.to_string();
    let idx = indice(def, &actual)?;
    let estado = est["estado"].as_str().unwrap_or("EN_CURSO").to_string();
    let fases = lista(def);
    let tira: Vec<String> = fases
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let marca = if estado == "COMPLETADO" || i < idx {
                "hecha"
            } else if i == idx {
                if estado == "CERRADO_PERDIDO" { "cerrada: oportunidad perdida" } else { "ACTUAL" }
            } else {
                "pendiente"
            };
            format!("{}. {} ({marca})", f["numero"], f["nombre"].as_str().unwrap_or(""))
        })
        .collect();
    let f = fases.get(idx)?;
    let crit: Vec<String> = criterios_fase(def, &est["criterios"], idx).iter().map(|c| format!("- [{}] {}", if c["ok"] == true { "x" } else { " " }, c["texto"].as_str().unwrap_or(""))).collect();
    let entregables = entregables_para_sesion(st, id, &actual).await.unwrap_or_default();
    Some(format!(
        "MOTOR DE FASES (es la fuente de verdad de en qué fase está el proyecto y qué falta para pasar a la siguiente: si el Cronograma, el Plan de trabajo u otro artefacto dice otra cosa, manda el motor y debes señalar la diferencia).\nPlantilla: {}. Estado del motor: {estado}.\nFase actual: {}. {}.\nObjetivo de la fase: {}\nFases: {}\nCriterios de la puerta de la fase actual (aprueba: {}; los marca una persona):\n{}\n{entregables}",
        def["nombre"].as_str().unwrap_or(""),
        f["numero"],
        f["nombre"].as_str().unwrap_or(""),
        f["objetivo"].as_str().unwrap_or(""),
        tira.join(" · "),
        f["puerta"]["aprobador"].as_str().unwrap_or(""),
        crit.join("\n"),
    ))
}

/// Los criterios de la puerta de la fase actual con su estado (para la IA de las sesiones). None si el motor no está en curso.
pub(crate) async fn criterios_actuales(st: &AppState, id: &str) -> Result<Option<(String, Vec<Value>)>, ApiError> {
    let Some(est) = cargar(st, id).await? else { return Ok(None) };
    if est["estado"] != "EN_CURSO" {
        return Ok(None);
    }
    let def = &est["definicion"];
    let actual = est["faseActual"].as_str().unwrap_or_default().to_string();
    let Some(idx) = indice(def, &actual) else { return Ok(None) };
    Ok(Some((actual, criterios_fase(def, &est["criterios"], idx))))
}

/// Marca (o desmarca) un entregable manual de la fase actual, con su evidencia (enlace o referencia).
async fn entregable(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let a = exigir_puede(&se)?;
    let est = cargar_iniciado(&st, &id).await?;
    exigir_en_curso(&est)?;
    let actual = est["faseActual"].as_str().unwrap_or_default();
    if s(&body, "fase").as_deref() != Some(actual) {
        return Err(ApiError::bad_request("Solo se marcan los entregables de la fase actual"));
    }
    let clave = s_no_vacio(&body, "clave").ok_or_else(|| ApiError::bad_request("Falta el entregable"))?;
    let r = requeridos_de_fase(est["plantilla"].as_str().unwrap_or(""), actual).into_iter().find(|r| r["clave"] == clave.as_str()).ok_or_else(|| ApiError::bad_request("Ese entregable no existe en esta fase"))?;
    if !matches!(r["verifica"]["tipo"].as_str(), Some("manual")) {
        return Err(ApiError::bad_request("Este entregable se verifica solo, con lo que hay en el sistema"));
    }
    let ok = body["ok"].as_bool().ok_or_else(|| ApiError::bad_request("Falta indicar si está listo"))?;
    let evidencia = s_no_vacio(&body, "evidencia").map(|e| e.chars().take(500).collect::<String>());
    if ok && !evidencia.as_deref().map(|e| e.starts_with("http://") || e.starts_with("https://")).unwrap_or(false) {
        return Err(ApiError::bad_request("Para marcarlo como listo deja el enlace (http:// o https://) al entregable en su formato esperado"));
    }
    let mut todos = est["entregables"].clone();
    if !todos.is_object() {
        todos = json!({});
    }
    if !todos[actual].is_object() {
        todos[actual] = json!({});
    }
    todos[actual][clave.as_str()] = if ok { json!({ "ok": true, "por": a.nombre, "en": ahora(&st).await, "evidencia": evidencia }) } else { json!({ "ok": false, "por": null, "en": null, "evidencia": evidencia }) };
    exec(&st.pool, r#"UPDATE "ProyectoFase" SET entregables = $2, "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(id), B::J(todos)]).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Marca como listo un entregable manual de la fase actual con la evidencia dada (la usa el archivo generado ya revisado por una persona).
pub(super) async fn marcar_entregable(st: &AppState, id: &str, fase: &str, clave: &str, quien: &str, evidencia: String) -> Result<(), ApiError> {
    let est = cargar_iniciado(st, id).await?;
    exigir_en_curso(&est)?;
    if est["faseActual"].as_str() != Some(fase) {
        return Err(ApiError::bad_request("Solo se marcan los entregables de la fase actual: este borrador es de otra fase"));
    }
    let r = requeridos_de_fase(est["plantilla"].as_str().unwrap_or(""), fase).into_iter().find(|r| r["clave"] == clave).ok_or_else(|| ApiError::bad_request("Ese entregable ya no existe en esta fase"))?;
    if r["verifica"]["tipo"] != "manual" {
        return Err(ApiError::bad_request("Este entregable se verifica solo, con lo que hay en el sistema"));
    }
    let mut todos = est["entregables"].clone();
    if !todos.is_object() {
        todos = json!({});
    }
    if !todos[fase].is_object() {
        todos[fase] = json!({});
    }
    todos[fase][clave] = json!({ "ok": true, "por": quien, "en": ahora(st).await, "evidencia": evidencia });
    exec(&st.pool, r#"UPDATE "ProyectoFase" SET entregables = $2, "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(id.into()), B::J(todos)]).await?;
    Ok(())
}

/// Da por hecha la actividad que produce un entregable: un archivo subido o aceptado es el resultado de esa actividad.
pub(super) async fn completar_actividad_de(st: &AppState, id: &str, fase: &str, clave: &str) {
    let Ok(est) = cargar_iniciado(st, id).await else { return };
    let def = &est["definicion"];
    let plantilla = est["plantilla"].as_str().unwrap_or_default();
    let Some(i) = indice(def, fase) else { return };
    for act in lista(def)[i]["actividades"].as_array().cloned().unwrap_or_default() {
        if entregable_de_actividad(plantilla, fase, &act).as_deref() != Some(clave) {
            continue;
        }
        if let Some(k) = act["clave"].as_str() {
            let _ = exec(
                &st.pool,
                r#"UPDATE "BacklogItem" SET status = 'DONE', "updatedAt" = NOW() WHERE id = (SELECT "backlogItemId" FROM "FaseActividad" WHERE "solucionId" = $1 AND fase = $2 AND clave = $3)"#,
                &[B::T(id.into()), B::T(fase.into()), B::T(k.into())],
            )
            .await;
        }
    }
}

async fn avanzar(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let a = exigir_puede(&se)?;
    let est = cargar_iniciado(&st, &id).await?;
    exigir_en_curso(&est)?;
    let def = &est["definicion"];
    let actual = est["faseActual"].as_str().unwrap_or_default();
    let idx = indice(def, actual).ok_or_else(|| ApiError::internal("Fase actual desconocida"))?;
    let forzar = body["forzar"] == true;
    if forzar && !a.super_admin {
        return Err(ApiError::forbidden("Solo un superadministrador puede saltarse los criterios de la puerta"));
    }
    let nota = s_no_vacio(&body, "nota");
    let nota_h = |n: Option<&str>| -> Option<String> {
        match (forzar, n) {
            (true, Some(n)) => Some(format!("FORZADO · {n}")),
            (true, None) => Some("FORZADO".into()),
            (false, n) => n.map(String::from),
        }
    };
    let mut faltan = pendientes(def, &est["criterios"], idx);
    {
        let lead_id = lead_de(&st, &id).await?;
        let mut ctx = contexto_recursos(&st, &id, lead_id.as_deref()).await?;
        ctx["plantilla"] = est["plantilla"].clone();
        ctx["manuales"] = est["entregables"].clone();
        ctx["actividades"] = Value::Array(filas_actividades(&st, &id).await);
        let ls = lista(def)[idx]["leadStatus"].as_str().unwrap_or_default().to_string();
        // En la puerta de resultado, perder la venta no exige entregables (solo ganarla).
        for r in requeridos_vista(&ctx, actual, &ls).iter().filter(|r| r["ok"] != true) {
            faltan.push(format!("Entregable: {}", r["titulo"].as_str().unwrap_or_default()));
        }
    }
    let revisar = |faltan: &Vec<String>| -> Result<(), ApiError> {
        if forzar || faltan.is_empty() {
            Ok(())
        } else {
            Err(ApiError::bad_request("Faltan criterios por cumplir en esta puerta").con_extra(json!({ "faltan": faltan })))
        }
    };

    if lista(def)[idx]["puerta"]["tipo"] == "RESULTADO" {
        match s(&body, "resultado").as_deref() {
            Some("GANADO") => {
                revisar(&faltan)?;
                confirmar_venta(&st, &id, def, &a, nota_h(nota.as_deref()).as_deref(), true).await?;
            }
            Some("PERDIDO") => {
                let motivo = s_no_vacio(&body, "motivo").ok_or_else(|| ApiError::bad_request("El motivo de pérdida es obligatorio"))?;
                cerrar_perdida(&st, &id, &a, &motivo, true).await?;
            }
            _ => return Err(ApiError::bad_request("En esta puerta hay que indicar el resultado: GANADO o PERDIDO")),
        }
    } else {
        revisar(&faltan)?;
        if idx + 1 >= lista(def).len() {
            exec(&st.pool, r#"UPDATE "ProyectoFase" SET estado = 'COMPLETADO', "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(id.clone())]).await?;
            historial(&st, &id, actual, "COMPLETADO", &a, nota_h(nota.as_deref()).as_deref()).await;
            notificar_admins(&st, &id, "Proyecto completado", "Se cerró la última fase del proyecto.").await;
        } else {
            mover(&st, &id, def, idx + 1, "AVANCE", &a, nota_h(nota.as_deref()).as_deref()).await?;
        }
    }
if body["resultado"] != "PERDIDO" {        let crit = criterios_fase(def, &est["criterios"], idx);        let nombre_fase = lista(def)[idx]["nombre"].as_str().unwrap_or(actual).to_string();        crate::routes::paquete_cierre::generar(&st, &id, actual, &nombre_fase, &crit, &a.nombre).await;    }
    let nuevo = fetch_text_opt(&st.pool, r#"SELECT "faseActual" FROM "ProyectoFase" WHERE "solucionId" = $1"#, &[B::T(id)]).await?;
    Ok(Json(json!({ "ok": true, "faseActual": nuevo })))
}

async fn retroceder(State(st): State<AppState>, se: Session, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let a = exigir_puede(&se)?;
    let est = cargar_iniciado(&st, &id).await?;
    exigir_en_curso(&est)?;
    let def = &est["definicion"];
    let actual = est["faseActual"].as_str().unwrap_or_default();
    let cur = indice(def, actual).ok_or_else(|| ApiError::internal("Fase actual desconocida"))?;
    let destino = s(&body, "fase").and_then(|c| indice(def, &c)).ok_or_else(|| ApiError::bad_request("Falta la fase a la que se vuelve"))?;
    if destino >= cur {
        return Err(ApiError::bad_request("Solo se puede volver a una fase anterior"));
    }
    if es_preventa(def, destino) && !es_preventa(def, cur) {
        return Err(ApiError::bad_request("La venta ya está confirmada: no se vuelve a la preventa"));
    }
    let motivo = s_no_vacio(&body, "motivo").ok_or_else(|| ApiError::bad_request("El motivo del retroceso es obligatorio"))?;
    // Las fases que se repiten empiezan con sus criterios sin marcar.
    let mut crit = est["criterios"].clone();
    let vacios = criterios_vacios(def);
    for i in destino..=cur {
        let k = clave_de(def, i);
        crit[&k] = vacios[&k].clone();
    }
    exec(&st.pool, r#"UPDATE "ProyectoFase" SET criterios = $2, "updatedAt" = NOW() WHERE "solucionId" = $1"#, &[B::T(id.clone()), B::J(crit)]).await?;
    mover(&st, &id, def, destino, "RETROCESO", &a, Some(&motivo)).await?;
    Ok(Json(json!({ "ok": true, "faseActual": clave_de(def, destino) })))
}

async fn prd_versiones(State(st): State<AppState>, _se: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(
        fetch_json(
            &st.pool,
            r#"SELECT COALESCE(jsonb_agg(to_jsonb(v) ORDER BY v.version DESC), '[]'::jsonb)
                 FROM (SELECT version, motivo, "usuarioId", length(contenido) AS chars, "createdAt" FROM "SolucionPrdVersion" WHERE "solucionId" = $1) v"#,
            &[B::T(id)],
        )
        .await?,
    ))
}

async fn prd_version(State(st): State<AppState>, _se: Session, Path((id, version)): Path<(String, i32)>) -> ApiResult<Json<Value>> {
    fetch_json_opt(
        &st.pool,
        r#"SELECT to_jsonb(v) FROM (SELECT version, motivo, contenido, "createdAt" FROM "SolucionPrdVersion" WHERE "solucionId" = $1 AND version = $2) v"#,
        &[B::T(id), B::I(version as i64)],
    )
    .await?
    .map(Json)
    .ok_or_else(|| ApiError::not_found("Esa versión del PRD no existe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_sesion_de_una_actividad_sabe_donde_guardar() {
        let t = encargo_de_actividad("PROYECTO_COMPLETO", "propuesta", "estimacion").unwrap();
        assert!(t.contains("Estimar esfuerzo y costo") && t.contains("entregable=\"estimacion\"") && t.contains("Documentar riesgos asociados"), "{t}");
        // La ficha del cliente no es un documento: no se ofrece una clave para escribirla
        assert!(!encargo_de_actividad("PROYECTO_COMPLETO", "propuesta", "completar_ficha").unwrap().contains("entregable="));
        assert!(encargo_de_actividad("PROYECTO_COMPLETO", "propuesta", "no_existe").is_none());
        let c = claves_de_documentos("PROYECTO_COMPLETO", "propuesta");
        assert!(c.contains("riesgos_asociados") && c.contains("propuesta_comercial") && !c.contains("video_demo"), "{c}");
    }

    #[test]
    fn la_plantilla_base_es_coherente() {
        validar_plantilla(&BASE).expect("plantilla base");
        assert_eq!(lista(&BASE).len(), 14);
        assert_eq!(lista(&BASE).iter().filter(|f| f["bloque"] == "PREVENTA").count(), 6);
        assert_eq!(indice(&BASE, FASE_ARRANQUE), Some(6));
    }

    /// La propuesta se arma con el acta, la demo, la estimación y la ficha: el PRD nace después, a partir de ella.
    #[test]
    fn la_propuesta_no_depende_del_prd() {
        assert_eq!(fuentes_excluidas("PROYECTO_COMPLETO", "propuesta"), vec!["prd".to_string()]);
        assert!(fuentes_excluidas("PROYECTO_COMPLETO", "arranque").is_empty());
        let mut f = lista(&BASE)[indice(&BASE, "propuesta").unwrap()].clone();
        f.as_object_mut().unwrap().remove("sinFuentes");
        assert!(!f.to_string().to_lowercase().contains("prd"));
    }

    /// Cada actividad produce un entregable y cada entregable lo produce una sola actividad (en las dos plantillas de fábrica).
    #[test]
    fn actividades_y_entregables_van_uno_a_uno() {
        for plantilla in [&*BASE, &*INTERNA] {
            for f in lista(plantilla) {
                let acts = f["actividades"].as_array().unwrap();
                let reqs: Vec<&str> = f["requeridos"].as_array().unwrap().iter().filter_map(|r| r["clave"].as_str()).collect();
                let mut usados: Vec<&str> = acts.iter().map(|a| a["entregable"].as_str().unwrap_or_else(|| panic!("{}: la actividad {} no tiene entregable", f["clave"], a["clave"]))).collect();
                usados.sort();
                let mut esperados = reqs.clone();
                esperados.sort();
                assert_eq!(usados, esperados, "{}: actividades y entregables no coinciden uno a uno", f["clave"]);
                assert!(esperados.windows(2).all(|w| w[0] != w[1]), "{}: entregable repetido", f["clave"]);
            }
        }
    }

    #[test]
    fn el_video_se_cumple_con_el_archivo_o_cerrando_la_actividad() {
        let ver = |videos: i64, status: &str| {
            let ctx = json!({ "plantilla": "PROYECTO_COMPLETO", "videos": videos, "actividades": [{ "fase": "propuesta", "clave": "video_demo", "status": status }] });
            requeridos_vista(&ctx, "propuesta", "PROPOSAL_SENT").into_iter().find(|x| x["clave"] == "video_demo").unwrap()["ok"] == true
        };
        assert!(!ver(0, "BACKLOG") && ver(0, "DONE") && ver(2, "DONE"));
        assert!(!ver(1, "BACKLOG"), "con el video listo falta que una persona cierre la actividad");
    }

    #[test]
    fn el_tipo_decide_la_naturaleza_y_la_plantilla() {
        for (tipo, nat) in [("PROJECT", "COMERCIAL"), ("DEMO", "COMERCIAL"), ("PARTNERSHIP", "COMERCIAL"), ("PRODUCT", "INTERNO"), ("INTERN", "INTERNO"), ("RARO", "COMERCIAL")] {
            assert_eq!(naturaleza_de_tipo(tipo), nat, "{tipo}");
        }
        assert_eq!(plantilla_de_tipo("PRODUCT")["codigo"], "INICIATIVA_INTERNA");
        assert_eq!(plantilla_de_tipo("INTERN")["codigo"], "INICIATIVA_INTERNA");
        assert_eq!(plantilla_de_tipo("PROJECT")["codigo"], "PROYECTO_COMPLETO");
        assert_eq!(plantilla_por_codigo("INICIATIVA_INTERNA")["codigo"], "INICIATIVA_INTERNA");
        assert_eq!(plantilla_por_codigo("")["codigo"], "PROYECTO_COMPLETO", "los proyectos viejos sin código usan la comercial");
    }

    #[test]
    fn la_plantilla_interna_es_coherente_y_no_tiene_venta() {
        validar_plantilla(&INTERNA).expect("plantilla interna");
        let fases = lista(&INTERNA);
        assert_eq!(fases.len(), 8);
        assert!(fases.iter().all(|f| f["bloque"] != "PREVENTA" && f["leadStatus"].is_null()), "sin preventa ni estados de lead");
        assert!(fases.iter().all(|f| f["puerta"]["tipo"] == "NORMAL"), "ninguna puerta decide una venta");
        assert_eq!(fases[0]["clave"], "idea");
        assert_eq!(fases[1]["puerta"]["aprobador"], "DIRECCION", "Dirección aprueba el caso de negocio");
        assert_eq!(INTERNA["naturaleza"], "INTERNO");
        assert_eq!(BASE["naturaleza"], "COMERCIAL");
        // sus claves de construcción siguen siendo las que usa la vista «dónde está»
        for c in ["diseno_plan", "construccion", "qa"] {
            assert!(indice(&INTERNA, c).is_some(), "{c}");
        }
        // una interna con una puerta de resultado se rechaza
        let mut p = INTERNA.clone();
        p["fases"][1]["puerta"]["tipo"] = json!("RESULTADO");
        assert!(validar_plantilla(&p).is_err());
        // y una interna con estado de lead también
        let mut p = INTERNA.clone();
        p["fases"][0]["leadStatus"] = json!("NEW");
        assert!(validar_plantilla(&p).is_err());
    }

    #[test]
    fn la_validacion_rechaza_plantillas_rotas() {
        let mut p = BASE.clone();
        p["fases"][3]["clave"] = json!("contacto");
        assert!(validar_plantilla(&p).is_err());
        let mut p = BASE.clone();
        p["fases"][0]["puerta"]["criterios"] = json!([]);
        assert!(validar_plantilla(&p).is_err());
        let mut p = BASE.clone();
        p["fases"][5]["puerta"]["tipo"] = json!("NORMAL");
        assert!(validar_plantilla(&p).is_err());
        let mut p = BASE.clone();
        p["fases"][1]["actividades"][0]["tipo"] = json!("ROBOT");
        assert!(validar_plantilla(&p).is_err());
        let mut p = BASE.clone();
        p["fases"][2]["leadStatus"] = json!("CONTACTED");
        assert!(validar_plantilla(&p).is_err());
    }

    #[test]
    fn estado_del_lead_lleva_a_su_fase() {
        let casos = [
            ("NEW", "identificacion"),
            ("CONTACTED", "contacto"),
            ("DIAGNOSIS", "diagnostico"),
            ("DEMO_VALIDATION", "demo"),
            ("PROPOSAL_SENT", "propuesta"),
            ("NEGOTIATION", "negociacion"),
        ];
        for (ls, fase) in casos {
            assert_eq!(destino_de_lead(&BASE, ls, None), Destino::Fase(fase.into()), "{ls}");
        }
        assert_eq!(destino_de_lead(&BASE, "RESULT", Some("WON")), Destino::Ganado);
        assert_eq!(destino_de_lead(&BASE, "RESULT", Some("LOST")), Destino::Perdido);
        assert_eq!(destino_de_lead(&BASE, "RESULT", None), Destino::Ninguno);
        assert_eq!(destino_de_lead(&BASE, "INVENTADO", None), Destino::Ninguno);
    }

    #[test]
    fn criterios_marcados_y_pendientes() {
        let mut g = criterios_vacios(&BASE);
        assert_eq!(pendientes(&BASE, &g, 0).len(), 3);
        g["identificacion"][1] = json!({ "ok": true, "por": "Ana", "en": "2026-10-09T10:00:00.000Z" });
        let c = criterios_fase(&BASE, &g, 0);
        assert_eq!(c[1]["ok"], true);
        assert_eq!(c[1]["por"], "Ana");
        assert_eq!(pendientes(&BASE, &g, 0).len(), 2);
        // un estado guardado vacío o desparejo no rompe: todo queda pendiente
        assert_eq!(pendientes(&BASE, &json!({}), 0).len(), 3);
    }

    #[test]
    fn cada_fase_dice_donde_esta_lo_suyo() {
        let ctx = json!({
            "solucionId": "S1", "leadId": "L1", "repositorio": "acme/app", "deployUrl": null, "deployStatus": null, "adjuntos": 2,
            "tareas": { "total": 4, "hechas": 4, "enCurso": 0, "fallidas": 0 },
            "prd": estado_documento(Some(r#"{"estadoDocumento":"APROBADO","resumenEjecutivo":"x","requisitos":[{"backlogItemId":"a"},{"backlogItemId":""}]}"#)),
            "diseno": estado_documento(Some("{}")), "plan": estado_documento(None),
            "notas": { "identificacion": { "chars": 120, "archivos": 1 } }, "arquitecturaNodos": 3,
            "propuestas": [{ "id": "P9", "status": "SENT" }],
        });
        let f = |c: &str| lista(&BASE)[indice(&BASE, c).unwrap()].clone();
        assert!(resolver_recursos(&f("identificacion"), &ctx).iter().all(|x| x["tipo"] != "LEAD_HUB"), "las notas de la fase ya no se ofrecen");
        let prop = resolver_recursos(&f("propuesta"), &ctx);
        assert_eq!(prop[0]["href"], "/proposals/P9");
        assert!(prop[0]["estado"].as_str().unwrap().contains("Enviada"));
        let arr = resolver_recursos(&f("arranque"), &ctx);
        assert_eq!(arr[0]["estado"], "Aprobado · 1/2 requisitos con tarea");
        assert_eq!(arr[0]["href"], "/solutions/pilots/S1?seccion=prd");
        assert_eq!(arr[2]["panel"], "adjuntos");
        let dis = resolver_recursos(&f("diseno_plan"), &ctx);
        assert_eq!(dis[0]["estado"], "3 componentes en el diagrama");
        assert_eq!(dis[0]["href"], "/solutions/pilots/S1?seccion=arquitectura");
        assert_eq!(dis[1]["nivel"], "vacio");
        assert_eq!(dis[2]["nivel"], "vacio");
        assert_eq!(dis[3]["nivel"], "ok");
        let demo = resolver_recursos(&f("demo"), &ctx);
        assert!(demo.iter().any(|r| r["tipo"] == "HUB_ARQUITECTURA") && demo.iter().any(|r| r["tipo"] == "HUB_DISENO"));
        assert!(f("demo")["actividades"].as_array().unwrap().iter().any(|a| a["clave"] == "esbozo_arquitectura"));
        assert!(f("construccion")["actividades"].as_array().unwrap().iter().any(|a| a["clave"] == "actualizar_diseno"));
        assert!(estado_documento(Some("{}"))["tiene"] == false && estado_documento(Some("no es json"))["tiene"] == false);
    }

    #[test]
    fn la_validacion_exige_recursos_conocidos() {
        let mut p = BASE.clone();
        p["fases"][0]["recursos"][0]["tipo"] = json!("NADA");
        assert!(validar_plantilla(&p).is_err());
        let mut p = BASE.clone();
        p["fases"][3]["recursos"] = json!(null);
        assert!(validar_plantilla(&p).is_err());
    }

    #[test]
    fn la_vista_marca_hechas_actual_y_pendientes() {
        let g = criterios_vacios(&BASE);
        let acts = vec![json!({ "fase": "diagnostico", "clave": "acta_requisitos", "backlogItemId": "x", "taskCode": null, "status": "DONE", "assigneeName": null })];
        let v = vista_fases(&BASE, "diagnostico", "EN_CURSO", &g, &acts, &json!({}));
        assert_eq!(v.len(), 14);
        assert_eq!(v[0]["estado"], "HECHA");
        assert_eq!(v[2]["estado"], "ACTUAL");
        assert_eq!(v[3]["estado"], "PENDIENTE");
        assert_eq!(v[2]["actividades"]["total"], 4);
        assert_eq!(v[2]["actividades"]["hechas"], 1);
        assert_eq!(vista_fases(&BASE, "negociacion", "CERRADO_PERDIDO", &g, &[], &json!({}))[5]["estado"], "CERRADA");
        assert!(vista_fases(&BASE, "entrega_cierre", "COMPLETADO", &g, &[], &json!({})).iter().all(|f| f["estado"] == "HECHA"));
    }

    #[test]
    fn cada_fase_de_cada_plantilla_tiene_roles_de_sesion_validos() {
        for cod in ["PROYECTO_COMPLETO", "INICIATIVA_INTERNA"] {
            for fase in lista(plantilla_por_codigo(cod)) {
                let clave = fase["clave"].as_str().unwrap();
                let roles = roles_de_fase(cod, clave);
                assert!(!roles.is_empty(), "{cod}/{clave} sin roles de sesión");
                for r in &roles {
                    assert!(["KICKOFF", "PLANIFICACION", "REVISION", "LIBRE"].contains(&r["tipo"].as_str().unwrap_or("")), "{cod}/{clave}: tipo inválido");
                    assert!(r["clave"].as_str().is_some() && r["titulo"].as_str().is_some() && r["objetivo"].as_str().is_some(), "{cod}/{clave}: rol incompleto");
                    assert!(!r["cierre"].as_array().unwrap().is_empty(), "{cod}/{clave}: sin lista de cierre");
                }
            }
        }
    }

    #[test]
    fn cada_fase_exige_al_menos_un_entregable_valido_y_se_evalua() {
        let tipos = ["reunion_lead", "documento", "documento_fase", "arquitectura", "propuesta", "tareas", "despliegue", "probador", "video_demo", "lead_registrado", "ficha_cliente", "ficha_contacto", "manual"];
        for cod in ["PROYECTO_COMPLETO", "INICIATIVA_INTERNA"] {
            for fase in lista(plantilla_por_codigo(cod)) {
                let clave = fase["clave"].as_str().unwrap();
                let req = requeridos_de_fase(cod, clave);
                assert!(!req.is_empty(), "{cod}/{clave} sin entregables requeridos");
                for r in &req {
                    assert!(tipos.contains(&r["verifica"]["tipo"].as_str().unwrap_or("")), "{cod}/{clave}: tipo de verificación desconocido");
                    assert!(r["clave"].as_str().is_some() && r["titulo"].as_str().is_some(), "{cod}/{clave}: entregable incompleto");
                }
                // con un contexto vacío ninguno se da por cumplido
                let v = requeridos_vista(&json!({ "plantilla": cod }), clave, "");
                assert!(v.iter().all(|x| x["ok"] == false), "{cod}/{clave}: algo se cumple sin datos");
            }
        }
    }

    #[test]
    fn los_entregables_automaticos_y_manuales_se_evaluan() {
        let ctx = json!({
            "plantilla": "PROYECTO_COMPLETO",
            "notas": { "diagnostico": { "chars": 120 }, "demo": { "chars": 40 }, "propuesta": { "chars": 60 }, "arranque": { "chars": 30 } }, "reuniones": 1, "arquitecturaNodos": 2,
            "prd": { "tiene": true, "estado": "APROBADO", "requisitos": 3 }, "propuestas": [ { "status": "SENT" } ],
            "docs": { "arranque": { "acta_arranque": { "chars": 100, "version": 1 } } },
            "manuales": { "arranque": { "acta_arranque": { "ok": true, "por": "x", "en": "hoy", "evidencia": "enlace" }, "revisar_mvp": { "ok": true, "por": "x", "en": "hoy", "evidencia": "enlace" } }, "diagnostico": { "reunion_diagnostico": { "ok": true, "por": "x", "en": "hoy", "evidencia": "enlace" } } },
            "ficha": { "ok": 11, "total": 11, "faltan": [], "okEsencial": 5, "totalEsencial": 5, "faltanEsenciales": [] },
        });
        let mut ctx = ctx;
        for fase in ["diagnostico", "propuesta", "arranque"] {
            for r in requeridos_de_fase("PROYECTO_COMPLETO", fase) {
                if r["verifica"]["tipo"] == "documento_fase" {
                    ctx["docs"][fase][r["clave"].as_str().unwrap()] = json!({ "chars": 100, "version": 1 });
                }
            }
        }
        // El estado del módulo de ventas («SENT») no basta: hace falta la versión aprobada y su envío registrado
        let env = |c: &Value| requeridos_vista(c, "propuesta", "PROPOSAL_SENT").into_iter().find(|x| x["clave"] == "propuesta_comercial").unwrap();
        assert!(env(&ctx)["ok"] == false && env(&ctx)["detalle"].as_str().unwrap().contains("apruebe"));
        ctx["propuestaEnvio"] = json!({ "aprobacion": { "version": 1, "valor": 18000000.0, "por": "Dirección" }, "envio": null });
        assert_eq!(env(&ctx)["detalle"], "Versión 1 aprobada por Dirección por $18.000.000: falta registrar su envío al cliente");
        ctx["docs"]["propuesta"]["propuesta_comercial"]["version"] = json!(2);
        assert!(env(&ctx)["ok"] == false && env(&ctx)["detalle"].as_str().unwrap().contains("falta aprobar la versión 2"));
        ctx["propuestaEnvio"]["envio"] = json!({ "version": 1, "valor": 18000000.0, "fecha": "2026-12-27", "canal": "Correo", "por": "Ana", "aprobo": "Dirección" });
        assert!(env(&ctx)["ok"] == true && env(&ctx)["detalle"].as_str().unwrap().contains("$18.000.000"));
        let v = requeridos_vista(&ctx, "diagnostico", "DIAGNOSIS");
        assert!(v.iter().all(|x| x["ok"] == true), "diagnóstico debería cumplirse: {v:?}");
        let faltan: Vec<Value> = requeridos_vista(&ctx, "propuesta", "PROPOSAL_SENT").into_iter().filter(|x| x["ok"] != true).map(|x| x["clave"].clone()).collect();
        assert_eq!(faltan, ["video_demo"], "solo falta el video de la demo");
        ctx["videos"] = json!(1);
        assert!(requeridos_vista(&ctx, "propuesta", "PROPOSAL_SENT").iter().all(|x| x["ok"] == true));
        assert!(requeridos_vista(&ctx, "negociacion", "NEGOTIATION").iter().any(|x| x["ok"] == false), "ACCEPTED debe exigirse para ganar");
        // nivel «básica»: con 5 de 5 esenciales basta aunque falten otros datos; la completa exige los 11
        let parcial = json!({ "plantilla": "PROYECTO_COMPLETO", "ficha": { "ok": 8, "total": 11, "faltan": [{ "etiqueta": "NIT" }], "okEsencial": 5, "totalEsencial": 5, "faltanEsenciales": [] } });
        assert!(requeridos_vista(&parcial, "identificacion", "NEW").iter().any(|x| x["clave"] == "ficha_cliente" && x["ok"] == true), "la ficha básica debe cumplirse con los 5 esenciales");
        assert!(requeridos_vista(&parcial, "propuesta", "PROPOSAL_SENT").iter().any(|x| x["clave"] == "ficha_cliente_completa" && x["ok"] == false), "la completa exige los 11");
        let arr = requeridos_vista(&ctx, "arranque", "");
        assert!(arr.iter().all(|x| x["ok"] == true) && arr.iter().any(|x| x["manual"] == true));
    }
}
