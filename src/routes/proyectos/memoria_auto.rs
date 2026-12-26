//! Memoria que se escribe sola. Cuando una sesión queda quieta (o se cierra) o cambia un documento, la IA dice qué hechos
//! duraderos dejó, como LÍNEAS sueltas con su cita; el motor las aplica. La IA nunca reescribe la memoria entera, así que no
//! puede borrar lo que ya había. Cada escritura es una versión «AUTOMATICA» que guarda sus líneas: se ve qué cambió y se deshace.
//! Lo que toca alcance o dinero, lo que no tiene cita comprobable y lo de sesiones privadas queda como propuesta para una persona.

use std::{sync::LazyLock, time::Duration};

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use regex::Regex;
use serde_json::{json, Value};

use super::{corta, etiqueta_autor, extraer_json, fecha_5, hoy_5, mensajes_listos, usuario, Msg};
use crate::{
    error::{ApiError, ApiResult},
    llm,
    session::Opcional,
    state::AppState,
    util::{exec, fetch_json, fetch_json_opt, fetch_text_opt, B},
};

const VIVO_INI: &str = "<!-- estado-vivo:inicio -->";
const VIVO_FIN: &str = "<!-- estado-vivo:fin -->";
const MAX_CARACTERES: usize = 30_000;
const SECCIONES: [&str; 5] = ["Decisiones", "Acuerdos con el cliente", "Restricciones", "Glosario", "Pendientes y preguntas abiertas"];
const AUTOR: &str = "Motor (memoria automática)";

const SYS: &str = "Mantienes la MEMORIA DE UN PROYECTO: un documento corto que la IA lee en todas las sesiones. Recibes la memoria actual y material nuevo (una conversación o los cambios de un documento) y dices qué líneas agregar o reemplazar.\n\nQué guardar: solo hechos duraderos. Decisiones tomadas, acuerdos con el cliente, restricciones, términos propios del proyecto, pendientes y preguntas abiertas. No guardes conversación, avances rutinarios, detalles que ya están en los documentos ni lo que la memoria ya dice.\n- Tampoco guardes estados que caducan ni cómo funciona el portal: documentos o propuestas por revisar o aceptar, tareas, fases y criterios (el bloque «Estado vivo» ya los lleva al día), claves de entregables, límites de las herramientas ni fallos técnicos.\n- Una decisión existe solo si la tomó una persona. Lo que el Asistente propone o afirma no es una decisión, salvo que una persona lo acepte.\n- Si algo nuevo contradice o actualiza una línea existente, reemplázala: copia esa línea EXACTA en \"reemplaza\". Si un pendiente se resolvió, reemplázalo por cómo se resolvió.\n- No inventes. Cada línea lleva en \"evidencia\" una cita LITERAL y corta del material nuevo que la respalda. En una conversación, la cita es de un mensaje de una persona, no del Asistente; si la persona solo aceptó algo («sí, dale»), cita esa aceptación.\n- Cada línea es una frase completa que se entiende sola, sin fecha (se agrega sola).\n- \"tipo\": ALCANCE si cambia lo que se va a entregar, los plazos o los compromisos; DINERO si toca precios, costos, pagos o presupuesto; NORMAL en lo demás.\n- Secciones: Decisiones, Acuerdos con el cliente, Restricciones, Glosario, Pendientes y preguntas abiertas.\nDevuelve SOLO un JSON: {\"lineas\": [{\"seccion\": \"…\", \"agregar\": \"…\", \"reemplaza\": null, \"tipo\": \"NORMAL\", \"evidencia\": \"…\"}]}. Máximo 8 líneas, las más importantes. Si no hay nada que guardar, que es lo normal: {\"lineas\": []}.";

// ═══════════════════════════ Lógica pura (con pruebas) ═══════════════════════════
/// Texto comparable: sin viñeta, fecha, énfasis ni diferencias de espacios o mayúsculas.
fn norma(t: &str) -> String {
    static INICIO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:[-*•]\s+)?(?:\d{4}-\d{2}-\d{2}\s*[·:—-]\s*)?").expect("re"));
    let t = INICIO.replace(t, "");
    t.to_lowercase().chars().filter(|c| !matches!(c, '*' | '_' | '`' | '"' | '«' | '»' | '“' | '”')).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Red de seguridad: aunque la IA lo marque NORMAL, esto lo decide una persona.
fn es_sensible(t: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\$\s*\d|\b(cop|usd|pesos?|d[oó]lares|millones|precios?|costos?|cobr\w+|tarifas?|presupuestos?|cotizaci[oó]n\w*|pagos?|pagar\w*|cuotas?|anticipos?|descuentos?|honorarios|factur\w+|iva)\b|\balcance\b|\b(incluy\w+|inclui\w+|exclu\w+)\b|\bfuera de(l)? (alcance|la propuesta|el proyecto)\b|\bplazos?\b|\bfechas? de entrega\b|\bcontratos?\b|\brequisitos?\b").expect("re")
    });
    RE.is_match(t)
}

/// Marca qué líneas quedan fuera del bloque «estado vivo», que se regenera solo y no se toca.
/// Las claves y tokens nunca se escriben en la memoria: la lee la IA en todas las sesiones y sus versiones no se borran.
fn sin_claves(t: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\b((?:clave|contraseña|password|pin|token|api[ _-]?key|secreto?)(?:\s+[\p{L}]+){0,4}?\s*[:=]?\s*[«"'`(]*)([^\s«»"'`,;()]*\d[^\s«»"'`,;()]*)"#).expect("re")
    });
    RE.replace_all(t, |c: &regex::Captures| {
        let v = &c[2];
        let secreto = v.chars().count() >= 6 && (v.chars().any(|x| x.is_alphabetic()) || v.chars().all(|x| x.is_ascii_digit()));
        if secreto { format!("{}[clave omitida]", &c[1]) } else { c[0].to_string() }
    })
    .into_owned()
}

fn editables(lineas: &[String]) -> Vec<bool> {
    let mut dentro = false;
    lineas
        .iter()
        .map(|l| {
            if l.contains(VIVO_INI) {
                dentro = true;
            }
            let e = !dentro;
            if l.contains(VIVO_FIN) {
                dentro = false;
            }
            e
        })
        .collect()
}

fn buscar(lineas: &[String], texto: &str) -> Option<usize> {
    let (n, ed) = (norma(texto), editables(lineas));
    (!n.is_empty()).then(|| lineas.iter().enumerate().position(|(i, l)| ed[i] && !l.trim_start().starts_with('#') && norma(l) == n)).flatten()
}

/// Aplica las líneas a la memoria. Devuelve el texto y lo que de verdad se aplicó (con la línea exacta que se quitó, para deshacer).
pub(super) fn aplicar(contenido: &str, ops: &[Value]) -> (String, Vec<Value>) {
    let mut l: Vec<String> = contenido.lines().map(String::from).collect();
    let mut hechas = vec![];
    for op in ops {
        let nueva = op["agregar"].as_str().unwrap_or("").trim().to_string();
        if nueva.is_empty() || buscar(&l, &nueva).is_some() {
            continue;
        }
        let mut hecha = op.clone();
        hecha["reemplaza"] = Value::Null;
        if let Some(i) = op["reemplaza"].as_str().and_then(|r| buscar(&l, r)) {
            hecha["reemplaza"] = json!(l[i]);
            l[i] = nueva;
        } else {
            let seccion = op["seccion"].as_str().unwrap_or(SECCIONES[0]);
            let ed = editables(&l);
            let titulo = l.iter().enumerate().position(|(i, x)| ed[i] && x.starts_with("## ") && norma(&x[3..]) == norma(seccion));
            match titulo {
                Some(t) => {
                    let fin = (t + 1..l.len()).find(|&i| !ed[i] || l[i].starts_with("# ") || l[i].starts_with("## ")).unwrap_or(l.len());
                    let pos = (t + 1..fin).rev().find(|&i| !l[i].trim().is_empty()).map(|i| i + 1).unwrap_or(t + 1);
                    l.insert(pos, nueva);
                }
                None => {
                    if l.last().map(|x| !x.trim().is_empty()).unwrap_or(false) {
                        l.push(String::new());
                    }
                    l.extend([format!("## {seccion}"), nueva]);
                }
            }
        }
        hechas.push(hecha);
    }
    (l.join("\n"), hechas)
}

/// Quita lo que puso una versión automática y devuelve lo que había reemplazado. No toca nada más de lo escrito después.
fn deshacer(contenido: &str, ops: &[Value]) -> (String, usize) {
    let mut l: Vec<String> = contenido.lines().map(String::from).collect();
    let mut n = 0;
    for op in ops.iter().rev() {
        let Some(i) = op["agregar"].as_str().and_then(|a| buscar(&l, a)) else { continue };
        match op["reemplaza"].as_str() {
            Some(r) => l[i] = r.to_string(),
            None => {
                l.remove(i);
            }
        }
        n += 1;
    }
    (l.join("\n"), n)
}

/// ¿El texto (ya normalizado) contiene la cita? Las muy cortas («sí», «dale») deben aparecer como palabras enteras.
fn contiene(texto: &str, cita: &str) -> bool {
    let cita = cita.trim_end_matches(['.', '…', ' ']);
    if cita.chars().count() >= 8 {
        return texto.contains(cita);
    }
    let palabras = |t: &str| format!(" {} ", t.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" "));
    !palabras(cita).trim().is_empty() && palabras(texto).contains(&palabras(cita))
}

/// Fecha del mensaje de donde sale la cita (primero los de personas): lo decidido en octubre lleva fecha de octubre aunque se lea hoy.
fn fecha_de(msgs: &[&Msg], evidencia: &str) -> String {
    let ev = norma(evidencia);
    let dice = |m: &&&Msg| contiene(&norma(&m.contenido.replace('\n', " ")), &ev);
    let m = msgs.iter().filter(|m| m.rol == "user").find(dice).or_else(|| msgs.iter().find(dice)).or(msgs.last());
    m.map(|m| fecha_5(&m.creado)).filter(|f| f.len() == 10).unwrap_or_else(hoy_5)
}

/// Convierte la respuesta de la IA en líneas listas para aplicar, ya clasificadas. `vetadas`: lo que una persona rechazó o deshizo.
fn preparar(salida: &Value, material: &str, memoria: &str, personas: Option<&str>, vetadas: &[String], fecha: &dyn Fn(&str) -> String, privada: bool) -> Vec<Value> {
    let (material, lineas) = (norma(&material.replace('\n', " ")), memoria.lines().map(String::from).collect::<Vec<_>>());
    let personas = personas.map(|p| norma(&p.replace('\n', " ")));
    let mut out: Vec<Value> = vec![];
    for x in salida["lineas"].as_array().cloned().unwrap_or_default().iter().take(12) {
        let txt = x["agregar"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let txt = corta(txt.trim_start_matches(['-', '*', '•', '#', ' ']), 400);
        let n = norma(&txt);
        if n.chars().count() < 8 || txt.contains("<!--") || vetadas.iter().any(|v| norma(v) == n) || out.iter().any(|o| norma(o["agregar"].as_str().unwrap_or("")) == n) {
            continue;
        }
        let seccion = SECCIONES.iter().find(|s| norma(s) == norma(x["seccion"].as_str().unwrap_or(""))).copied().unwrap_or(SECCIONES[0]);
        let reemplaza = x["reemplaza"].as_str().and_then(|r| buscar(&lineas, r)).map(|i| lineas[i].clone());
        let evidencia = x["evidencia"].as_str().unwrap_or("").trim().to_string();
        let ev = norma(&evidencia);
        // Lo que solo dijo el Asistente no es un hecho del proyecto: ni se escribe ni se pregunta.
        if personas.as_deref().map(|p| !contiene(p, &ev)).unwrap_or(false) && contiene(&material, &ev) {
            continue;
        }
        let motivo = if privada {
            Some("viene de una sesión privada")
        } else if x["tipo"] == "DINERO" || x["tipo"] == "ALCANCE" || es_sensible(&txt) || es_sensible(&evidencia) || reemplaza.as_deref().map(es_sensible).unwrap_or(false) {
            Some("toca alcance o dinero")
        } else if !contiene(&material, &ev) {
            Some("no se encontró la cita que lo respalda")
        } else {
            None
        };
        let linea = if seccion == "Glosario" { format!("- {txt}") } else { format!("- {} · {txt}", fecha(&evidencia)) };
        out.push(json!({ "seccion": seccion, "agregar": sin_claves(&linea), "reemplaza": reemplaza, "evidencia": corta(&sin_claves(&evidencia), 300), "porAprobar": motivo }));
    }
    out
}

/// Siguiente tramo de la conversación sin leer: (texto, hasta qué mensaje llega). Siempre avanza al menos un mensaje.
fn tramo(msgs: &[Msg], desde: i64) -> Option<(String, i64)> {
    let (mut t, mut hasta) = (String::new(), None);
    for m in msgs.iter().filter(|m| m.orden > desde) {
        let parte = format!("{}: {}\n\n", etiqueta_autor(m), corta(&m.contenido, if m.rol == "user" { 5000 } else { 1800 }));
        if hasta.is_some() && t.chars().count() + parte.chars().count() > 24_000 {
            break;
        }
        t.push_str(&parte);
        hasta = Some(m.orden);
    }
    hasta.map(|h| (t, h))
}

/// Qué líneas se quitaron y cuáles se agregaron entre dos textos.
fn diferencia(antes: &str, ahora: &str) -> Option<String> {
    let limpias = |t: &str| t.lines().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
    let (a, b) = (limpias(antes), limpias(ahora));
    let quitadas: Vec<_> = a.iter().filter(|x| !b.contains(x)).cloned().collect();
    let nuevas: Vec<_> = b.iter().filter(|x| !a.contains(x)).cloned().collect();
    (!quitadas.is_empty() || !nuevas.is_empty()).then(|| format!("YA NO DICE:\n{}\n\nAHORA DICE:\n{}", corta(&quitadas.join("\n"), 8000), corta(&nuevas.join("\n"), 14_000)))
}

// ═══════════════════════════ Escritura ═══════════════════════════
/// Escribe la versión nueva dentro de la transacción abierta por quien llama.
pub(super) async fn escribir_version(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: &str, version: i64, contenido: &str, origen: &str, autor: &str, nota: &str, ops: Option<Value>) -> Result<(), sqlx::Error> {
    sqlx::query(r#"INSERT INTO "ProyectoMemoriaVersion" ("solucionId", version, contenido, origen, autor, nota, ops) VALUES ($1, $2::int, $3, $4, $5, $6, $7)"#)
        .bind(id).bind(version).bind(contenido).bind(origen).bind(autor)
        .bind(Some(nota.chars().take(200).collect::<String>()).filter(|x| !x.is_empty()))
        .bind(ops)
        .execute(&mut **tx).await?;
    sqlx::query(
        r#"INSERT INTO "ProyectoMemoria" ("solucionId", contenido, version, "actualizadoPor", "updatedAt") VALUES ($1, $2, $3::int, $4, NOW())
           ON CONFLICT ("solucionId") DO UPDATE SET contenido = $2, version = $3::int, "actualizadoPor" = $4, "updatedAt" = NOW()"#,
    )
    .bind(id).bind(contenido).bind(version).bind(autor)
    .execute(&mut **tx).await?;
    Ok(())
}

/// Versión y texto vigentes, bloqueados hasta que termine la transacción.
pub(super) async fn vigente(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: &str) -> Result<(i64, String), sqlx::Error> {
    // El proyecto puede no tener memoria aún: el candado sobre la Solución evita que dos escrituras creen la versión 1 a la vez.
    sqlx::query(r#"SELECT 1 FROM "Solucion" WHERE id = $1 FOR NO KEY UPDATE"#).bind(id).execute(&mut **tx).await?;
    let a: Option<(i32, String)> = sqlx::query_as(r#"SELECT version, contenido FROM "ProyectoMemoria" WHERE "solucionId" = $1 FOR UPDATE"#).bind(id).fetch_optional(&mut **tx).await?;
    Ok(a.map(|a| (a.0 as i64, a.1)).unwrap_or((0, String::new())))
}

/// Le pregunta a la IA qué deja este material. No escribe nada.
async fn extraer(st: &AppState, id: &str, fuente: &str, material: &str, personas: Option<&str>, fecha: &(dyn Fn(&str) -> String + Sync), privada: bool) -> Result<Vec<Value>, String> {
    let e = |e: sqlx::Error| e.to_string();
    let nombre = fetch_text_opt(&st.pool, r#"SELECT nombre FROM "Solucion" WHERE id = $1"#, &[B::T(id.into())]).await.map_err(e)?.unwrap_or_default();
    let memoria = fetch_text_opt(&st.pool, r#"SELECT contenido FROM "ProyectoMemoria" WHERE "solucionId" = $1"#, &[B::T(id.into())]).await.map_err(e)?.unwrap_or_default();
    let v = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(o->>'agregar'), '[]'::jsonb) FROM (
             SELECT ops FROM "ProyectoMemoriaVersion" WHERE "solucionId" = $1 AND "deshechaEn" IS NOT NULL AND ops IS NOT NULL
             UNION ALL SELECT ops FROM "ProyectoMemoriaPropuesta" WHERE "solucionId" = $1 AND estado IN ('RECHAZADA', 'PENDIENTE') AND ops IS NOT NULL) x, jsonb_array_elements(x.ops) o"#,
        &[B::T(id.into())],
    )
    .await
    .map_err(e)?;
    let vetadas: Vec<String> = v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let recientes = vetadas.iter().rev().take(30).cloned().collect::<Vec<_>>().join("\n");
    let prompt = format!(
        "Proyecto: {nombre}\n\nMEMORIA ACTUAL:\n{}\n\nYA RECHAZADO O EN ESPERA DE APROBACIÓN (no lo repitas ni lo digas de otra forma):\n{}\n\nMATERIAL NUEVO · {fuente}:\n{material}",
        if memoria.trim().is_empty() { "(vacía)" } else { memoria.trim() },
        if recientes.is_empty() { "(nada)" } else { &recientes }
    );
    let salida = llm::call_open_code(st, SYS, &prompt, &format!("proyecto-memoria-{id}"), 8000, 170).await?;
    let j = extraer_json(&salida).filter(|j| j["lineas"].is_array()).ok_or_else(|| format!("la IA no devolvió el formato esperado ({} caracteres): {} […] {}", salida.chars().count(), corta(&salida, 80), salida.chars().skip(salida.chars().count().saturating_sub(80)).collect::<String>()))?;
    Ok(preparar(&j, material, &memoria, personas, &vetadas, fecha, privada))
}

/// Escribe lo seguro, deja por aprobar lo demás y avisa.
async fn guardar(st: &AppState, id: &str, fuente: &str, sesion: Option<&str>, lineas: Vec<Value>) -> Result<(), String> {
    let e = |e: sqlx::Error| e.to_string();
    let (por_aprobar, directas): (Vec<Value>, Vec<Value>) = lineas.into_iter().partition(|o| o["porAprobar"].is_string());
    let mut tx = st.pool.begin().await.map_err(e)?;
    let (mut version, mut contenido) = vigente(&mut tx, id).await.map_err(e)?;
    let (nuevo, hechas) = aplicar(&contenido, &directas);
    if nuevo.chars().count() > MAX_CARACTERES {
        return Err("la memoria superaría los 30.000 caracteres".into());
    }
    if !hechas.is_empty() {
        version += 1;
        escribir_version(&mut tx, id, version, &nuevo, "AUTOMATICA", AUTOR, fuente, Some(json!(hechas))).await.map_err(e)?;
        contenido = nuevo;
    }
    // Lo que ya está en la memoria no se vuelve a preguntar.
    let (propuesto, pendientes) = aplicar(&contenido, &por_aprobar);
    if !pendientes.is_empty() {
        let resumen = pendientes.iter().filter_map(|o| o["agregar"].as_str()).map(|l| l.trim_start_matches("- ")).collect::<Vec<_>>().join(" ");
        sqlx::query(r#"INSERT INTO "ProyectoMemoriaPropuesta" ("solucionId", "sesionId", "contenidoPropuesto", "resumenCambios", "baseVersion", ops, fuente) VALUES ($1, $2, $3, $4, $5::int, $6, $7)"#)
            .bind(id).bind(sesion).bind(&propuesto).bind(corta(&resumen, 600)).bind(version).bind(json!(pendientes)).bind(fuente)
            .execute(&mut *tx).await.map_err(e)?;
    }
    tx.commit().await.map_err(e)?;
    let nombre = fetch_text_opt(&st.pool, r#"SELECT nombre FROM "Solucion" WHERE id = $1"#, &[B::T(id.into())]).await.ok().flatten().unwrap_or_default();
    let lista = |v: &[Value]| corta(&v.iter().filter_map(|o| o["agregar"].as_str()).map(|l| l.trim_start_matches("- ")).collect::<Vec<_>>().join(" / "), 400);
    if !hechas.is_empty() {
        crate::routes::fases::notificar_admins(st, id, "La memoria se actualizó sola", &format!("{nombre} · {fuente}: {} Puedes deshacerlo en Memoria.", lista(&hechas))).await;
    }
    if !pendientes.is_empty() {
        crate::routes::fases::notificar_admins(st, id, "La memoria necesita tu aprobación", &format!("{nombre} · {fuente}: {}", lista(&pendientes))).await;
    }
    Ok(())
}

// ═══════════════════════════ De dónde aprende ═══════════════════════════
/// Mueve la marca de lectura de la sesión solo si sigue donde se dejó.
async fn mover(st: &AppState, sid: &str, de: i64, a: i64) -> Result<u64, sqlx::Error> {
    exec(&st.pool, r#"UPDATE "ProyectoSesion" SET "memoriaHasta" = $2::int, "memoriaFallos" = 0, "memoriaReintento" = NULL WHERE id = $1 AND COALESCE("memoriaHasta", 0) = $3::int"#, &[B::T(sid.into()), B::I(a), B::I(de)]).await
}

/// Lee lo que falta de una sesión, por tramos. Si dos procesos coinciden, solo escribe el que logra mover la marca.
pub(super) async fn desde_sesion(st: &AppState, sid: &str) -> Result<(), String> {
    let e = |e: sqlx::Error| e.to_string();
    let msgs = mensajes_listos(st, sid).await.map_err(e)?;
    loop {
        let Some(s) = fetch_json_opt(&st.pool, r#"SELECT jsonb_build_object('sol', "solucionId", 't', titulo, 'p', privada, 'h', COALESCE("memoriaHasta", 0)) FROM "ProyectoSesion" WHERE id = $1 AND tipo <> 'BITACORA'"#, &[B::T(sid.into())]).await.map_err(e)? else { return Ok(()) };
        let (sol, desde) = (s["sol"].as_str().unwrap_or("").to_string(), s["h"].as_i64().unwrap_or(0));
        let Some((texto, hasta)) = tramo(&msgs, desde) else { return Ok(()) };
        let fuente = format!("sesión «{}»", corta(s["t"].as_str().unwrap_or(""), 80));
        let leidos: Vec<&Msg> = msgs.iter().filter(|m| m.orden > desde && m.orden <= hasta).collect();
        let personas = leidos.iter().filter(|m| m.rol == "user").map(|m| m.contenido.as_str()).collect::<Vec<_>>().join("\n");
        let lineas = if !personas.trim().is_empty() { extraer(st, &sol, &fuente, &texto, Some(&personas), &|ev| fecha_de(&leidos, ev), s["p"] == true).await? } else { vec![] };
        if mover(st, sid, desde, hasta).await.map_err(e)? == 0 {
            return Ok(());
        }
        if let Err(m) = guardar(st, &sol, &fuente, Some(sid), lineas).await {
            let _ = mover(st, sid, hasta, desde).await;
            return Err(m);
        }
    }
}

/// Compara el documento con lo último que la memoria vio de él.
async fn desde_documento(st: &AppState, id: &str, clave: &str) -> Result<(), String> {
    let e = |e: sqlx::Error| e.to_string();
    let Some((nombre, ahora)) = crate::routes::impacto::texto_de_artefacto(st, id, clave).await.map_err(e)? else { return Ok(()) };
    let antes = fetch_text_opt(&st.pool, r#"SELECT contenido FROM "MemoriaFuente" WHERE "solucionId" = $1 AND clave = $2"#, &[B::T(id.into()), B::T(clave.into())]).await.map_err(e)?;
    let fuente = format!("cambio en «{nombre}»");
    let lineas = match antes.as_deref().and_then(|a| diferencia(a, &ahora)) {
        Some(d) => extraer(st, id, &fuente, &d, None, &|_| hoy_5(), false).await?,
        None => vec![],
    };
    guardar(st, id, &fuente, None, lineas).await?;
    exec(&st.pool, r#"INSERT INTO "MemoriaFuente" ("solucionId", clave, contenido) VALUES ($1, $2, $3) ON CONFLICT ("solucionId", clave) DO UPDATE SET contenido = $3, fallos = 0, reintento = NULL, "updatedAt" = NOW()"#, &[B::T(id.into()), B::T(clave.into()), B::T(ahora)]).await.map_err(e)?;
    Ok(())
}

async fn vuelta(st: &AppState) -> Result<(), sqlx::Error> {
    // Conversaciones quietas hace 20 minutos con algo sin leer. Las privadas esperan a que su dueño las cierre.
    let ses = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(x.id), '[]'::jsonb) FROM (
             SELECT s.id FROM "ProyectoSesion" s JOIN "ProyectoMensaje" m ON m."sesionId" = s.id
              WHERE s.tipo <> 'BITACORA' AND NOT COALESCE(s.privada, false) AND (s."memoriaReintento" IS NULL OR s."memoriaReintento" < NOW())
              GROUP BY s.id, s."memoriaHasta"
             HAVING MAX(m.orden) FILTER (WHERE m.rol = 'user' AND m.estado = 'LISTO') > COALESCE(s."memoriaHasta", 0)
                AND MAX(m."updatedAt") < NOW() - interval '20 minutes'
              ORDER BY MAX(m."updatedAt") LIMIT 3) x"#,
        &[],
    )
    .await?;
    for sid in ses.as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str()) {
        if let Err(m) = desde_sesion(st, sid).await {
            tracing::error!("[memoria] sesión {sid}: {}", corta(&m, 300));
            // Tras 3 fallos seguidos se da por leída, para no insistir para siempre con lo mismo.
            exec(
                &st.pool,
                r#"UPDATE "ProyectoSesion" s SET "memoriaReintento" = NOW() + interval '1 hour', "memoriaFallos" = CASE WHEN "memoriaFallos" >= 2 THEN 0 ELSE "memoriaFallos" + 1 END,
                     "memoriaHasta" = CASE WHEN "memoriaFallos" >= 2 THEN (SELECT MAX(orden) FROM "ProyectoMensaje" WHERE "sesionId" = s.id) ELSE "memoriaHasta" END WHERE id = $1"#,
                &[B::T(sid.into())],
            )
            .await?;
        }
    }
    // Documentos con cambios asentados hace 10 minutos. La primera vez solo se toma nota de lo que dicen.
    let docs = fetch_json(
        &st.pool,
        r#"SELECT COALESCE(jsonb_agg(jsonb_build_array(x."solucionId", x.clave)), '[]'::jsonb) FROM (
             SELECT v."solucionId", v.clave FROM "ArtefactoVista" v JOIN "ArtefactoTipo" t ON t.clave = v.clave
               LEFT JOIN "MemoriaFuente" f ON f."solucionId" = v."solucionId" AND f.clave = v.clave
              WHERE (t.fuente->>'tipo' = 'documento_fase' OR t.fuente->>'columna' IN ('prd', 'disenoTecnico', 'planEjecucion', 'cronograma'))
                AND (f.clave IS NULL OR (v."updatedAt" > f."updatedAt" AND v."updatedAt" < NOW() - interval '10 minutes' AND (f.reintento IS NULL OR f.reintento < NOW())))
              ORDER BY (f.clave IS NULL) DESC, v."updatedAt" LIMIT 40) x"#,
        &[],
    )
    .await?;
    for d in docs.as_array().cloned().unwrap_or_default() {
        let (id, clave) = (d[0].as_str().unwrap_or(""), d[1].as_str().unwrap_or(""));
        if let Err(m) = desde_documento(st, id, clave).await {
            tracing::error!("[memoria] {id}/{clave}: {}", corta(&m, 300));
            exec(
                &st.pool,
                r#"UPDATE "MemoriaFuente" SET reintento = NOW() + interval '1 hour', fallos = CASE WHEN fallos >= 2 THEN 0 ELSE fallos + 1 END,
                     "updatedAt" = CASE WHEN fallos >= 2 THEN NOW() ELSE "updatedAt" END WHERE "solucionId" = $1 AND clave = $2"#,
                &[B::T(id.into()), B::T(clave.into())],
            )
            .await?;
        }
    }
    Ok(())
}

pub(super) fn iniciar(st: AppState) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            if let Err(e) = vuelta(&st).await {
                tracing::error!("[memoria] {e}");
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

// ═══════════════════════════ Marcha atrás ═══════════════════════════
pub(super) async fn deshacer_version(State(st): State<AppState>, o: Opcional, Path((id, v)): Path<(String, i64)>) -> ApiResult<Json<Value>> {
    let u = usuario(&o)?;
    let mut tx = st.pool.begin().await?;
    let (version, contenido) = vigente(&mut tx, &id).await?;
    let ops: Option<Value> = sqlx::query_scalar(r#"UPDATE "ProyectoMemoriaVersion" SET "deshechaPor" = $3, "deshechaEn" = NOW() WHERE "solucionId" = $1 AND version = $2::int AND ops IS NOT NULL AND "deshechaEn" IS NULL RETURNING ops"#)
        .bind(&id).bind(v).bind(&u.nombre).fetch_optional(&mut *tx).await?;
    let Some(ops) = ops else { return Err(ApiError::new(StatusCode::CONFLICT, "Esa versión ya se deshizo o no fue automática")) };
    let (nuevo, n) = deshacer(&contenido, ops.as_array().map(Vec::as_slice).unwrap_or(&[]));
    if n == 0 {
        return Err(ApiError::new(StatusCode::CONFLICT, "Lo que escribió esa versión ya no está en la memoria: no hay nada que deshacer"));
    }
    escribir_version(&mut tx, &id, version + 1, &nuevo, "MANUAL", &u.nombre, &format!("Deshace la versión {v}"), None).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "version": version + 1 })))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEM: &str = "<!-- estado-vivo:inicio -->\n## Decisiones\n- viva\n<!-- estado-vivo:fin -->\n\n## Decisiones\n- 2026-01-01 · Se usa PostgreSQL\n\n## Glosario\n- SLA: tiempo de respuesta";

    #[test]
    fn las_claves_no_se_guardan() {
        assert_eq!(sin_claves("usuario Demos, con correo a@b.co y clave Prueba.2026*, que entra"), "usuario Demos, con correo a@b.co y clave [clave omitida], que entra");
        assert_eq!(sin_claves("La contraseña del usuario es: «Abc12345»"), "La contraseña del usuario es: «[clave omitida]»");
        assert_eq!(sin_claves("el token sk-1a2b3c4d"), "el token [clave omitida]");
        for t in ["La clave del entregable es `registro_demo`", "La fase 5 es clave para el proyecto", "2026-12-14 · Se usan 3 aseguradoras"] {
            assert_eq!(sin_claves(t), t);
        }
    }

    fn op(seccion: &str, agregar: &str, reemplaza: Option<&str>) -> Value {
        json!({ "seccion": seccion, "agregar": agregar, "reemplaza": reemplaza })
    }

    #[test]
    fn agrega_en_su_seccion_sin_tocar_el_estado_vivo() {
        let (t, h) = aplicar(MEM, &[op("Decisiones", "- 2026-02-02 · El login es con Google", None)]);
        assert_eq!(h.len(), 1);
        assert!(t.contains("- 2026-01-01 · Se usa PostgreSQL\n- 2026-02-02 · El login es con Google\n\n## Glosario"));
        assert!(t.starts_with("<!-- estado-vivo:inicio -->\n## Decisiones\n- viva\n<!-- estado-vivo:fin -->"));
    }

    #[test]
    fn crea_la_seccion_si_no_existe_y_no_repite() {
        let (t, _) = aplicar("", &[op("Restricciones", "- Solo KVM4", None)]);
        assert_eq!(t, "## Restricciones\n- Solo KVM4");
        assert!(aplicar(MEM, &[op("Decisiones", "- 2026-05-05 · se usa **PostgreSQL**", None)]).1.is_empty(), "ya estaba, con otra fecha");
    }

    #[test]
    fn deshacer_devuelve_el_texto_original_y_respeta_lo_posterior() {
        let ops = [op("Decisiones", "- 2026-02-02 · Se usa MySQL", Some("Se usa PostgreSQL")), op("Glosario", "- NOC: mesa de monitoreo", None)];
        let (t, h) = aplicar(MEM, &ops);
        assert!(!t.contains("PostgreSQL"));
        assert_eq!(deshacer(&t, &h), (MEM.to_string(), 2));
        let (t2, _) = aplicar(&t, &[op("Decisiones", "- Otra posterior", None)]);
        let (d, _) = deshacer(&t2, &h);
        assert!(d.contains("Se usa PostgreSQL") && d.contains("- Otra posterior") && !d.contains("NOC"));
    }

    #[test]
    fn alcance_dinero_y_lo_no_comprobable_van_a_una_persona() {
        let material = "Freddy: decidimos usar el logo azul. El módulo de pagos queda fuera del alcance. Son $ 5.000.000";
        let j = json!({ "lineas": [
            { "seccion": "Decisiones", "agregar": "El logo es azul", "tipo": "NORMAL", "evidencia": "Decidimos usar el logo azul" },
            { "seccion": "Decisiones", "agregar": "No hay módulo extra", "tipo": "NORMAL", "evidencia": "queda fuera del alcance" },
            { "seccion": "Decisiones", "agregar": "El total son $5.000.000", "tipo": "NORMAL", "evidencia": "Son $ 5.000.000" },
            { "seccion": "Decisiones", "agregar": "El logo es verde oscuro", "tipo": "NORMAL", "evidencia": "usar el logo verde" },
            { "seccion": "Decisiones", "agregar": "Algo ya rechazado", "tipo": "NORMAL", "evidencia": "logo azul" },
        ] });
        let r = preparar(&j, material, MEM, None, &["- 2025-01-01 · algo ya rechazado".into()], &|_| "2026-12-26".into(), false);
        assert_eq!(r.len(), 4);
        assert!(r[0]["porAprobar"].is_null() && r[0]["agregar"] == "- 2026-12-26 · El logo es azul");
        assert!(r[1..].iter().all(|o| o["porAprobar"].is_string()));
        assert!(preparar(&j, material, MEM, None, &[], &|_| "2026-12-26".into(), true).iter().all(|o| o["porAprobar"].is_string()), "sesión privada");
    }

    #[test]
    fn el_tramo_siempre_avanza_y_no_pierde_mensajes() {
        let m = |orden: i64, n: usize| Msg { orden, rol: "user".into(), contenido: "a".repeat(n), autor: None, creado: String::new() };
        let msgs: Vec<Msg> = (1..=8).map(|i| m(i, 4900)).collect();
        let (mut desde, mut vistos) = (0, 0);
        while let Some((_, h)) = tramo(&msgs, desde) {
            assert!(h > desde);
            vistos += h - desde;
            desde = h;
        }
        assert_eq!(vistos, 8);
    }

    #[test]
    fn lo_que_solo_dijo_la_ia_no_entra() {
        let j = json!({ "lineas": [
            { "seccion": "Decisiones", "agregar": "Habrá un chat interno", "tipo": "NORMAL", "evidencia": "agregar un chat interno" },
            { "seccion": "Decisiones", "agregar": "Se usa el color azul", "tipo": "NORMAL", "evidencia": "sí" },
        ] });
        let r = preparar(&j, "Asistente: podríamos agregar un chat interno. Freddy: sí, el azul", MEM, Some("sí, el azul"), &[], &|_| "2026-12-26".into(), false);
        assert_eq!(r.len(), 1);
        assert!(r[0]["agregar"] == "- 2026-12-26 · Se usa el color azul" && r[0]["porAprobar"].is_null());
        assert!(!contiene("la visita fue así", "sí") && contiene("bueno, sí.", "sí"));
    }

    #[test]
    fn cada_linea_lleva_la_fecha_de_su_mensaje() {
        let m = |rol: &str, c: &str, f: &str| Msg { orden: 1, rol: rol.into(), contenido: c.into(), autor: None, creado: f.into() };
        let (a, b, c) = (m("assistant", "Propongo usar **azul**", "2026-10-20T15:00:00.000Z"), m("user", "Vale, usar azul.", "2026-10-22T03:00:00.000Z"), m("user", "gracias", "2026-12-01T15:00:00.000Z"));
        assert_eq!(fecha_de(&[&a, &b, &c], "usar azul."), "2026-10-21", "la de la persona, en hora de Colombia");
        assert_eq!(fecha_de(&[&a, &b, &c], "no aparece"), "2026-12-01");
    }

    #[test]
    fn la_diferencia_ignora_lo_igual() {
        assert!(diferencia("a\n\nb", "a\n  b").is_none());
        let d = diferencia("a\nb", "a\nc").unwrap();
        assert!(d.contains("YA NO DICE:\nb") && d.contains("AHORA DICE:\nc"));
    }
}
