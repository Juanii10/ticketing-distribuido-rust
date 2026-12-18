//! Tests del participante del commit en dos fases: qué contesta a cada mensaje, que un mensaje
//! repetido recibe la misma respuesta y que lo anotado en el log sobrevive a un reinicio.

use common::estado_operacion::EstadoOperacion;
use common::participante::Participante;
use common::respuesta_participante::RespuestaParticipante;
use std::fs;
use std::path::PathBuf;

/// Ruta de un log nuevo para un test, en el directorio temporal.
fn log_nuevo(nombre: &str) -> String {
    let ruta: PathBuf =
        std::env::temp_dir().join(format!("participante-{nombre}-{}.log", std::process::id()));
    let _ = fs::remove_file(&ruta);
    ruta.to_str().unwrap().to_string()
}

#[test]
fn el_prepare_reserva_y_repetido_contesta_lo_mismo_sin_volver_a_decidir() {
    let mut participante = Participante::abrir(&log_nuevo("prepare")).unwrap();
    assert_eq!(
        participante.preparar("op-1", "1000", || true),
        (RespuestaParticipante::Ready, false)
    );
    // la segunda vez diría que no puede, pero ya contestó: vale lo que dijo la primera
    assert_eq!(
        participante.preparar("op-1", "1000", || false),
        (RespuestaParticipante::Ready, true)
    );
    assert_eq!(
        participante.preparar("op-2", "500", || false),
        (RespuestaParticipante::Rechazado, false)
    );
    assert_eq!(
        participante.preparar("op-2", "500", || true),
        (RespuestaParticipante::Rechazado, true)
    );
    assert_eq!(participante.estado("op-1"), Some(EstadoOperacion::Lista));
    assert_eq!(
        participante.estado("op-2"),
        Some(EstadoOperacion::Rechazada)
    );
    assert_eq!(participante.datos("op-1"), Some("1000"));
}

#[test]
fn el_commit_se_hace_una_sola_vez() {
    let mut participante = Participante::abrir(&log_nuevo("commit")).unwrap();
    participante.preparar("op-1", "1000", || true);
    assert_eq!(
        participante.commit("op-1"),
        (RespuestaParticipante::Finished, false)
    );
    assert_eq!(
        participante.commit("op-1"),
        (RespuestaParticipante::Finished, true)
    );
    assert_eq!(participante.estado("op-1"), Some(EstadoOperacion::Hecha));
    // después del commit, un PREPARE atrasado recibe el READY de la primera vez
    assert_eq!(
        participante.preparar("op-1", "1000", || false),
        (RespuestaParticipante::Ready, true)
    );
}

#[test]
fn no_hay_commit_de_lo_que_no_dijo_ready() {
    let mut participante = Participante::abrir(&log_nuevo("sin-ready")).unwrap();
    assert_eq!(
        participante.commit("nunca-llego"),
        (RespuestaParticipante::Error("NO_PREPARADA"), false)
    );
    participante.preparar("rechazada", "1000", || false);
    assert_eq!(
        participante.commit("rechazada"),
        (RespuestaParticipante::Error("NO_PREPARADA"), false)
    );
    assert_eq!(participante.estado("nunca-llego"), None);
}

#[test]
fn el_abort_deshace_lo_reservado_y_ya_no_se_puede_confirmar() {
    let mut participante = Participante::abrir(&log_nuevo("abort")).unwrap();
    participante.preparar("op-1", "1000", || true);
    assert_eq!(
        participante.abort("op-1"),
        (RespuestaParticipante::Finished, false)
    );
    assert_eq!(
        participante.abort("op-1"),
        (RespuestaParticipante::Finished, true)
    );
    assert_eq!(
        participante.estado("op-1"),
        Some(EstadoOperacion::Deshecha { estaba_lista: true })
    );
    assert_eq!(
        participante.commit("op-1"),
        (RespuestaParticipante::Error("YA_ABORTADA"), true)
    );
    // el PREPARE repetido contesta lo de la primera vez, pero no vuelve a reservar nada
    assert_eq!(
        participante.preparar("op-1", "1000", || true),
        (RespuestaParticipante::Ready, true)
    );
    assert_eq!(
        participante.estado("op-1"),
        Some(EstadoOperacion::Deshecha { estaba_lista: true })
    );
}

#[test]
fn un_abort_que_llega_antes_que_el_prepare_hace_que_el_prepare_se_rechace() {
    let mut participante = Participante::abrir(&log_nuevo("abort-antes")).unwrap();
    assert_eq!(
        participante.abort("op-1"),
        (RespuestaParticipante::Finished, false)
    );
    assert_eq!(
        participante.preparar("op-1", "1000", || true),
        (RespuestaParticipante::Rechazado, true)
    );
    assert_eq!(
        participante.estado("op-1"),
        Some(EstadoOperacion::Deshecha {
            estaba_lista: false
        })
    );
}

#[test]
fn una_operacion_confirmada_no_se_aborta() {
    let mut participante = Participante::abrir(&log_nuevo("confirmada")).unwrap();
    participante.preparar("op-1", "1000", || true);
    participante.commit("op-1");
    assert_eq!(
        participante.abort("op-1"),
        (RespuestaParticipante::Error("YA_CONFIRMADA"), true)
    );
    assert_eq!(participante.estado("op-1"), Some(EstadoOperacion::Hecha));
}

#[test]
fn al_reabrir_el_log_recuerda_lo_que_habia_contestado() {
    let ruta = log_nuevo("reabrir");
    {
        let mut participante = Participante::abrir(&ruta).unwrap();
        participante.preparar("lista", "1000", || true);
        participante.preparar("rechazada", "2000", || false);
        participante.preparar("hecha", "ana@mail.com 7-0-0-1 7-0-0-2", || true);
        participante.commit("hecha");
        participante.preparar("deshecha", "4000", || true);
        participante.abort("deshecha");
    }
    let mut participante = Participante::abrir(&ruta).unwrap();
    assert_eq!(participante.estado("lista"), Some(EstadoOperacion::Lista));
    assert_eq!(
        participante.estado("rechazada"),
        Some(EstadoOperacion::Rechazada)
    );
    assert_eq!(participante.estado("hecha"), Some(EstadoOperacion::Hecha));
    assert_eq!(
        participante.estado("deshecha"),
        Some(EstadoOperacion::Deshecha { estaba_lista: true })
    );
    assert_eq!(
        participante.datos("hecha"),
        Some("ana@mail.com 7-0-0-1 7-0-0-2")
    );
    // la que había dicho READY antes de caerse recibe ahora su COMMIT, y lo hace
    assert_eq!(
        participante.commit("lista"),
        (RespuestaParticipante::Finished, false)
    );
    assert_eq!(
        participante.commit("hecha"),
        (RespuestaParticipante::Finished, true)
    );
    assert_eq!(
        fs::read_to_string(&ruta).unwrap(),
        "READY lista 1000\nRECHAZADO rechazada 2000\nREADY hecha ana@mail.com 7-0-0-1 7-0-0-2\n\
         COMMIT hecha\nREADY deshecha 4000\nABORT deshecha\nCOMMIT lista\n"
    );
}

#[test]
fn una_linea_que_quedo_a_medias_se_descarta_al_reabrir() {
    let ruta = log_nuevo("a-medias");
    fs::write(&ruta, "READY op-1 1000\nCOMMIT op").unwrap();
    let mut participante = Participante::abrir(&ruta).unwrap();
    assert_eq!(participante.estado("op-1"), Some(EstadoOperacion::Lista));
    participante.commit("op-1");
    assert_eq!(
        fs::read_to_string(&ruta).unwrap(),
        "READY op-1 1000\nCOMMIT op-1\n"
    );
}

#[test]
fn un_log_con_una_linea_que_no_se_entiende_no_se_abre() {
    let ruta = log_nuevo("roto");
    fs::write(&ruta, "READY op-1 1000\nCUALQUIERA op-1\n").unwrap();
    assert!(Participante::abrir(&ruta).is_err());
}
