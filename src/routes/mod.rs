use axum::Router;

use crate::state::AppState;

pub mod administracion;
pub mod artefactos;
pub mod catalogo_artefactos;
pub mod metricas;
pub mod estado_vivo;
pub mod pruebas_aceptacion;
pub mod fuentes;
pub mod reuniones_proyecto;
pub mod impacto;
pub mod operacion;
pub mod conocimiento;
pub mod biblioteca;
pub mod paquete_cierre;
pub mod auth;
pub mod agentes;
pub mod agentes_ficha;
pub mod gateway;
pub mod aichat;
pub mod backlog;
pub mod catalogos;
pub mod demo_gate;
pub mod demos_catalogo;
pub mod infra_demos;
pub mod central;
pub mod council;
pub mod dashboard;
pub mod ejecutor;
pub mod fases;
pub mod plantillas;
pub mod plantillas_doc;
pub mod ficha;
pub mod notas;
pub mod gestion;
pub mod hub;
pub mod leads;
pub mod misc;
pub mod motor;
pub mod orion;
pub mod meetings;
pub mod profile;
pub mod propuestas_docs;
pub mod prospecting;
pub mod realtime;
pub mod prospeccion;
pub mod proyectos;
pub mod seguimiento;
pub mod tipos;
pub mod triggers;
pub mod solucion_hub;
pub mod soluciones_ia;
pub mod users;
pub mod varios;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(users::router())
        .merge(profile::router())
        .merge(meetings::router())
        .merge(dashboard::router())
        .merge(leads::router())
        .merge(hub::router())
        .merge(aichat::router())
        .merge(catalogos::router())
        .merge(demos_catalogo::router())
        .merge(demo_gate::router())
        .merge(infra_demos::router())
        .merge(prospecting::router())
        .merge(backlog::router())
        .merge(misc::router())
        .merge(gestion::router())
        .merge(administracion::router())
        .merge(varios::router())
        .merge(orion::router())
        .merge(council::router())
        .merge(prospeccion::router())
        .merge(proyectos::router())
        .merge(seguimiento::router())
        .merge(agentes::router())
        .merge(agentes_ficha::router())
        .merge(gateway::router())
        .merge(triggers::router())
        .merge(soluciones_ia::router())
        .merge(solucion_hub::router())
        .merge(artefactos::router())
        .merge(catalogo_artefactos::router())
        .merge(metricas::router())
        .merge(estado_vivo::router())
        .merge(pruebas_aceptacion::router())
        .merge(fuentes::router())
        .merge(reuniones_proyecto::router())
        .merge(impacto::router())
        .merge(operacion::router())
        .merge(conocimiento::router())
        .merge(biblioteca::router())
        .merge(ejecutor::router())
        .merge(fases::router())
        .merge(plantillas::router())
        .merge(plantillas_doc::router())
        .merge(tipos::router())
        .merge(ficha::router())
        .merge(notas::router())
        .merge(central::router())
        .merge(propuestas_docs::router())
        .merge(realtime::router())
        .merge(auth::router())
}
