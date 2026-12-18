//! Tests del log de un nodo: anotar una entrada no la aplica, confirmar aplica en orden, y un nodo
//! que arranca aplica solo hasta su último registro de commit.

use inventario::asiento_id::AsientoId;
use inventario::estado_asiento::EstadoAsiento;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::entrada_log::EntradaLog;
use nodo::estado_replicado::EstadoReplicado;
use nodo::linea_log::LineaLog;
use nodo::log_disco::LogDisco;
use nodo::log_nodo::LogNodo;
use nodo::operacion::Operacion;
use std::fs;
use std::path::PathBuf;

/// Estado inicial con un evento de una fila de diez asientos.
fn estado() -> EstadoReplicado {
    EstadoReplicado::nuevo(vec![Evento::nuevo(7, "Prueba", vec![Zona::nueva(1, 10)])])
}

/// `RESERVAR` del asiento `numero` con id de reserva `seq`.
fn reservar(seq: u64, numero: u16) -> Operacion {
    Operacion::Reservar {
        id_pedido: format!("p-{seq}"),
        evento: 7,
        reserva: seq,
        duracion_ms: 1_000,
        asientos: vec![AsientoId::nuevo(0, 0, numero)],
    }
}

/// Línea de entrada del log con esa secuencia, de la época 3.
fn linea(seq: u64, numero: u16) -> LineaLog {
    LineaLog::Entrada(EntradaLog {
        seq,
        epoca: 3,
        operacion: reservar(seq, numero),
    })
}

/// Si el asiento `numero` está libre en el estado del log.
fn libre(log: &LogNodo, numero: u16) -> bool {
    let evento = log.replicado().evento(7).unwrap();
    evento.estado(AsientoId::nuevo(0, 0, numero)) == Some(EstadoAsiento::Libre)
}

/// Ruta única en el directorio temporal para un test.
fn ruta(nombre: &str) -> String {
    let mut ruta: PathBuf = std::env::temp_dir();
    ruta.push(format!("log-nodo-test-{}-{nombre}.log", std::process::id()));
    let _ = fs::remove_file(&ruta);
    ruta.to_string_lossy().to_string()
}

#[test]
fn anotar_una_entrada_no_la_aplica() {
    let mut log = LogNodo::nuevo(estado());
    let anotada = log.agregar(3, reservar(1, 0));

    assert_eq!(anotada, linea(1, 0));
    assert_eq!(log.ultima_seq(), 1);
    assert_eq!(log.confirmado(), 0);
    assert!(log.replicado().reserva(1).is_none());
    assert!(libre(&log, 0));
}

#[test]
fn confirmar_aplica_en_orden_y_devuelve_el_registro_de_commit() {
    let mut log = LogNodo::nuevo(estado());
    log.agregar(3, reservar(1, 0));
    log.agregar(3, reservar(2, 1));
    log.agregar(3, reservar(3, 2));

    assert_eq!(log.confirmar_hasta(2), Ok(Some(LineaLog::Commit(2))));

    assert_eq!(log.confirmado(), 2);
    assert!(log.replicado().reserva(1).is_some());
    assert!(log.replicado().reserva(2).is_some());
    // la tercera sigue anotada y sin aplicar
    assert_eq!(log.ultima_seq(), 3);
    assert!(log.replicado().reserva(3).is_none());
    assert!(libre(&log, 2));
}

#[test]
fn confirmar_no_pasa_de_la_ultima_entrada_anotada() {
    let mut log = LogNodo::nuevo(estado());
    log.agregar(3, reservar(1, 0));

    // el líder puede avisar un commit más adelantado que lo que esta réplica tiene anotado
    assert_eq!(log.confirmar_hasta(5), Ok(Some(LineaLog::Commit(1))));
    assert_eq!(log.confirmado(), 1);
}

#[test]
fn confirmar_lo_ya_confirmado_no_hace_nada() {
    let mut log = LogNodo::nuevo(estado());
    log.agregar(3, reservar(1, 0));
    log.confirmar_hasta(1).unwrap();

    assert_eq!(log.confirmar_hasta(1), Ok(None));
    assert_eq!(log.confirmar_hasta(0), Ok(None));
    assert_eq!(log.confirmado(), 1);
}

#[test]
fn una_entrada_confirmada_que_no_se_puede_aplicar_es_un_error() {
    let mut log = LogNodo::nuevo(estado());
    log.agregar(3, reservar(1, 0));
    // la segunda quiere el mismo asiento: no se puede aplicar después de la primera
    log.agregar(3, reservar(2, 0));

    assert!(log.confirmar_hasta(2).is_err());
    // quedó confirmado hasta la anterior
    assert_eq!(log.confirmado(), 1);
}

#[test]
fn al_recuperar_se_aplica_solo_hasta_el_ultimo_registro_de_commit() {
    let lineas = [
        linea(1, 0),
        linea(2, 1),
        LineaLog::Commit(1),
        linea(3, 2),
        LineaLog::Commit(2),
        linea(4, 3),
    ];

    let log = LogNodo::recuperar(estado(), &lineas).unwrap();

    assert_eq!(log.ultima_seq(), 4);
    assert_eq!(log.confirmado(), 2);
    assert!(log.replicado().reserva(2).is_some());
    // la 3 y la 4 están anotadas, pero no se sabe si se confirmaron: no se aplican
    assert!(log.entrada(3).is_some());
    assert!(log.replicado().reserva(3).is_none());
    assert!(libre(&log, 2));
    assert!(libre(&log, 3));
}

#[test]
fn un_log_sin_registros_de_commit_no_aplica_nada() {
    let log = LogNodo::recuperar(estado(), &[linea(1, 0), linea(2, 1)]).unwrap();

    assert_eq!(log.ultima_seq(), 2);
    assert_eq!(log.confirmado(), 0);
    assert!(log.replicado().reserva(1).is_none());
}

#[test]
fn un_log_que_no_se_puede_seguir_no_se_recupera() {
    // falta la entrada 2
    assert!(LogNodo::recuperar(estado(), &[linea(1, 0), linea(3, 2)]).is_err());
    // commit de una entrada que no está anotada
    assert!(LogNodo::recuperar(estado(), &[linea(1, 0), LineaLog::Commit(2)]).is_err());
    // una entrada confirmada que no se puede aplicar
    let repetida = [linea(1, 0), linea(2, 0), LineaLog::Commit(2)];
    assert!(LogNodo::recuperar(estado(), &repetida).is_err());
}

#[test]
fn las_lineas_del_log_van_y_vuelven_igual() {
    for linea in [linea(1, 0), LineaLog::Commit(7)] {
        assert_eq!(LineaLog::parsear(&linea.to_string()), Ok(linea));
    }
    assert_eq!(linea(5, 4).to_string(), "5 3 RESERVAR p-5 7 5 1000 0-0-4");
    assert_eq!(LineaLog::Commit(5).to_string(), "COMMIT 5");
    assert!(LineaLog::parsear("COMMIT").is_err());
    assert!(LineaLog::parsear("COMMIT cinco").is_err());
    assert!(LineaLog::parsear("1 3").is_err());
    assert!(LineaLog::parsear("1 3 SALTAR 4").is_err());
}

#[test]
fn lo_anotado_en_disco_reconstruye_el_mismo_log() {
    let ruta = ruta("reconstruye");
    let mut log = LogNodo::nuevo(estado());
    {
        let (mut disco, lineas) = LogDisco::abrir(&ruta, true).unwrap();
        assert!(lineas.is_empty());
        // como lo hace el líder: anota y espera al disco; el commit no espera
        let primera = log.agregar(3, reservar(1, 0));
        disco.anotar(&[primera], true).unwrap();
        let commit = log.confirmar_hasta(1).unwrap().unwrap();
        disco.anotar(&[commit], false).unwrap();
        let segunda = log.agregar(3, reservar(2, 1));
        disco.anotar(&[segunda], true).unwrap();
    }

    let (_, lineas) = LogDisco::abrir(&ruta, true).unwrap();
    assert_eq!(lineas, vec![linea(1, 0), LineaLog::Commit(1), linea(2, 1)]);
    let recuperado = LogNodo::recuperar(estado(), &lineas).unwrap();
    assert_eq!(recuperado.ultima_seq(), log.ultima_seq());
    assert_eq!(recuperado.confirmado(), log.confirmado());
    assert!(recuperado.replicado().reserva(1).is_some());
    assert!(recuperado.replicado().reserva(2).is_none());
    let _ = fs::remove_file(&ruta);
}

#[test]
fn sin_esperar_al_disco_el_log_se_escribe_igual() {
    let ruta = ruta("sin-sync");
    {
        let (mut disco, _) = LogDisco::abrir(&ruta, false).unwrap();
        disco
            .anotar(&[linea(1, 0), LineaLog::Commit(1)], true)
            .unwrap();
    }
    let (_, lineas) = LogDisco::abrir(&ruta, false).unwrap();
    assert_eq!(lineas, vec![linea(1, 0), LineaLog::Commit(1)]);
    let _ = fs::remove_file(&ruta);
}

#[test]
fn adoptar_una_epoca_mayor_devuelve_la_linea_para_el_disco() {
    let mut log = LogNodo::nuevo(estado());
    assert_eq!(log.epoca(), 0);

    assert_eq!(log.adoptar_epoca(7), Some(LineaLog::Epoca(7)));
    assert_eq!(log.epoca(), 7);
    // una época igual o menor no cambia nada ni escribe nada
    assert_eq!(log.adoptar_epoca(7), None);
    assert_eq!(log.adoptar_epoca(3), None);
    assert_eq!(log.epoca(), 7);
}

#[test]
fn un_nodo_que_se_reinicia_vuelve_con_la_ultima_epoca_que_adopto() {
    // adoptó la 3, anotó una entrada, y después adoptó la 11 sin llegar a anotar nada de ella
    let lineas = [
        LineaLog::Epoca(3),
        linea(1, 0),
        LineaLog::Commit(1),
        LineaLog::Epoca(11),
    ];

    let log = LogNodo::recuperar(estado(), &lineas).unwrap();

    assert_eq!(log.epoca(), 11);
    assert_eq!(log.entrada(1).unwrap().epoca, 3);
    // y por eso ya no adopta una anterior
    let mut log = log;
    assert_eq!(log.adoptar_epoca(7), None);
}

#[test]
fn la_epoca_recuperada_nunca_es_menor_que_la_de_una_entrada() {
    // un log sin líneas de época, como los de antes de que se anotaran
    let log = LogNodo::recuperar(estado(), &[linea(1, 0)]).unwrap();
    assert_eq!(log.epoca(), 3);
}

#[test]
fn la_linea_de_epoca_va_y_vuelve_igual_y_llega_al_disco() {
    assert_eq!(LineaLog::Epoca(11).to_string(), "EPOCA 11");
    assert_eq!(LineaLog::parsear("EPOCA 11"), Ok(LineaLog::Epoca(11)));
    assert!(LineaLog::parsear("EPOCA once").is_err());

    let ruta = ruta("epoca");
    let mut log = LogNodo::nuevo(estado());
    {
        let (mut disco, _) = LogDisco::abrir(&ruta, true).unwrap();
        // se anota y se espera al disco antes de contestar el mensaje que trajo la época
        let adoptada = log.adoptar_epoca(7).unwrap();
        disco.anotar(&[adoptada], true).unwrap();
    }
    let (_, lineas) = LogDisco::abrir(&ruta, true).unwrap();
    assert_eq!(lineas, vec![LineaLog::Epoca(7)]);
    assert_eq!(LogNodo::recuperar(estado(), &lineas).unwrap().epoca(), 7);
    let _ = fs::remove_file(&ruta);
}
