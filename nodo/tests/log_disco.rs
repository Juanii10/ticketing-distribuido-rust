//! Tests del log en disco: lo que se anota se vuelve a leer igual, un archivo corrupto no se usa
//! a medias, y quien lee el archivo desde afuera del nodo ve solo las entradas confirmadas.

use inventario::asiento_id::AsientoId;
use nodo::entrada_log::EntradaLog;
use nodo::linea_log::LineaLog;
use nodo::log_disco::{self, LogDisco};
use nodo::operacion::Operacion;
use std::fs;
use std::path::PathBuf;

/// Ruta única en el directorio temporal para un test.
fn ruta(nombre: &str) -> String {
    let mut ruta: PathBuf = std::env::temp_dir();
    ruta.push(format!(
        "nodo-test-{}-{}-{nombre}.log",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    ruta.to_string_lossy().to_string()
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

/// La línea de una entrada con esa secuencia, época y operación.
fn entrada(seq: u64, epoca: u64, operacion: Operacion) -> LineaLog {
    LineaLog::Entrada(EntradaLog {
        seq,
        epoca,
        operacion,
    })
}

/// Las secuencias y épocas de las entradas confirmadas del archivo.
fn confirmadas(ruta: &str) -> Vec<(u64, u64)> {
    log_disco::leer_confirmadas(ruta)
        .unwrap()
        .iter()
        .map(|entrada| (entrada.seq, entrada.epoca))
        .collect()
}

#[test]
fn lo_anotado_se_vuelve_a_leer_igual_y_en_orden() {
    let ruta = ruta("ida-y-vuelta");
    let (mut disco, lineas) = LogDisco::abrir(&ruta, true).unwrap();
    assert!(lineas.is_empty());
    let anotadas = vec![
        LineaLog::Epoca(3),
        entrada(1, 3, reservar(1, 0)),
        entrada(
            2,
            3,
            Operacion::Preparar {
                reserva: 1,
                operacion_id: "op-a".to_string(),
                email: "ana@mail.com".to_string(),
                monto: 150_000,
                en_ms: 0,
            },
        ),
        LineaLog::Commit(2),
        LineaLog::Epoca(7),
        entrada(3, 7, Operacion::Abortar { reserva: 1 }),
    ];
    disco.anotar(&anotadas[..2], true).unwrap();
    disco.anotar(&anotadas[2..4], false).unwrap();
    disco.anotar(&anotadas[4..], true).unwrap();
    drop(disco);

    let (_, lineas) = LogDisco::abrir(&ruta, true).unwrap();
    assert_eq!(lineas, anotadas);
    let texto = fs::read_to_string(&ruta).unwrap();
    let escritas: Vec<&str> = texto.lines().collect();
    assert_eq!(escritas[0], "EPOCA 3");
    assert_eq!(escritas[1], "1 3 RESERVAR p-1 7 1 1000 0-0-0");
    assert_eq!(escritas[3], "COMMIT 2");
    let _ = fs::remove_file(&ruta);
}

#[test]
fn abrir_de_nuevo_sigue_agregando_al_final() {
    let ruta = ruta("seguir");
    {
        let (mut disco, _) = LogDisco::abrir(&ruta, false).unwrap();
        disco
            .anotar(&[entrada(1, 3, reservar(1, 0))], true)
            .unwrap();
    }
    {
        let (mut disco, lineas) = LogDisco::abrir(&ruta, false).unwrap();
        assert_eq!(lineas.len(), 1);
        disco.anotar(&[LineaLog::Commit(1)], false).unwrap();
    }
    let (_, lineas) = LogDisco::abrir(&ruta, false).unwrap();
    assert_eq!(
        lineas,
        vec![entrada(1, 3, reservar(1, 0)), LineaLog::Commit(1)]
    );
    let _ = fs::remove_file(&ruta);
}

#[test]
fn un_log_con_una_linea_que_no_se_entiende_no_se_abre() {
    let ruta = ruta("corrupto");
    fs::write(
        &ruta,
        "1 3 RESERVAR p-1 7 1 1000 0-0-0\nesto no es una entrada\n",
    )
    .unwrap();
    let Err(error) = LogDisco::abrir(&ruta, true) else {
        panic!("abrió un log corrupto");
    };
    assert!(error.contains("línea 2"), "{error}");
    assert!(log_disco::leer_confirmadas(&ruta).is_err());
    let _ = fs::remove_file(&ruta);
}

#[test]
fn abrir_crea_el_directorio_si_no_existe() {
    let base = ruta("dir");
    let ruta = format!("{base}.d/sub/nodo.log");
    let (mut disco, lineas) = LogDisco::abrir(&ruta, true).unwrap();
    assert!(lineas.is_empty());
    disco
        .anotar(&[entrada(1, 0, reservar(1, 0))], true)
        .unwrap();
    assert!(fs::metadata(&ruta).is_ok());
    let _ = fs::remove_dir_all(format!("{base}.d"));
}

#[test]
fn desde_afuera_se_leen_solo_las_entradas_confirmadas() {
    let ruta = ruta("confirmadas");
    fs::write(
        &ruta,
        "EPOCA 3\n1 3 VACIA\n2 3 RESERVAR p-2 7 2 1000 0-0-0\nCOMMIT 1\n3 3 RESERVAR p-3 7 3 1000 0-0-1\n",
    )
    .unwrap();
    assert_eq!(confirmadas(&ruta), vec![(1, 3)]);

    // llega el commit de la 2: la 3 sigue sin confirmar
    fs::write(
        &ruta,
        "EPOCA 3\n1 3 VACIA\n2 3 RESERVAR p-2 7 2 1000 0-0-0\nCOMMIT 1\n3 3 RESERVAR p-3 7 3 1000 0-0-1\nCOMMIT 2\n",
    )
    .unwrap();
    assert_eq!(confirmadas(&ruta), vec![(1, 3), (2, 3)]);
    let _ = fs::remove_file(&ruta);
}

#[test]
fn un_log_sin_registros_de_commit_no_tiene_nada_confirmado() {
    let ruta = ruta("sin-commit");
    fs::write(&ruta, "1 3 VACIA\n2 3 RESERVAR p-2 7 2 1000 0-0-0\n").unwrap();
    assert!(confirmadas(&ruta).is_empty());
    let _ = fs::remove_file(&ruta);
}

#[test]
fn de_una_entrada_reemplazada_vale_la_ultima_que_se_anoto() {
    // el nodo anotó las seq 2 y 3 en la época 3, no se confirmaron, y siguiendo al líder de la
    // época 5 las reemplazó: en el archivo quedan las dos versiones y vale la última
    let ruta = ruta("reemplazada");
    fs::write(
        &ruta,
        "1 3 VACIA\nCOMMIT 1\n2 3 RESERVAR p-2 7 2 1000 0-0-0\n3 3 RESERVAR p-3 7 3 1000 0-0-1\n\
         EPOCA 5\n2 5 VACIA\nCOMMIT 2\n",
    )
    .unwrap();
    assert_eq!(confirmadas(&ruta), vec![(1, 3), (2, 5)]);
    let _ = fs::remove_file(&ruta);
}

#[test]
fn un_archivo_que_no_se_puede_seguir_no_se_lee_a_medias() {
    let ruta = ruta("fuera-de-orden");
    // falta la seq 2
    fs::write(&ruta, "1 3 VACIA\n3 3 RESERVAR p-3 7 3 1000 0-0-2\n").unwrap();
    assert!(log_disco::leer_confirmadas(&ruta).is_err());
    // un commit de algo que no está
    fs::write(&ruta, "1 3 VACIA\nCOMMIT 2\n").unwrap();
    assert!(log_disco::leer_confirmadas(&ruta).is_err());
    // una entrada que reemplaza a una confirmada
    fs::write(&ruta, "1 3 VACIA\nCOMMIT 1\n1 5 VACIA\n").unwrap();
    assert!(log_disco::leer_confirmadas(&ruta).is_err());
    let _ = fs::remove_file(&ruta);
}
