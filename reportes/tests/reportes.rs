//! Las dos alternativas dan el mismo reporte, y solo cuentan lo que se llegó a confirmar.

use analytics::resumen_ventas::ResumenVentas;
use inventario::asiento_id::AsientoId;
use inventario::evento::Evento;
use inventario::zona::Zona;
use nodo::estado_replicado::EstadoReplicado;
use nodo::log_nodo::LogNodo;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;
use reportes::reporte::Reporte;
use reportes::{reporte_desde_archivo, reporte_en_hilo};
use std::fs;
use std::sync::Mutex;

/// Ruta única en el directorio temporal para un test.
fn ruta(nombre: &str) -> String {
    let mut ruta = std::env::temp_dir();
    ruta.push(format!("reportes-test-{}-{nombre}.log", std::process::id()));
    ruta.to_string_lossy().into_owned()
}

/// El log de un nodo con dos eventos de 20 asientos, en cuatro filas de 5.
fn nodo_nuevo() -> LogNodo {
    let eventos = vec![
        Evento::nuevo(1, "uno", vec![Zona::nueva(4, 5)]),
        Evento::nuevo(2, "dos", vec![Zona::nueva(4, 5)]),
    ];
    LogNodo::nuevo(EstadoReplicado::nuevo(eventos))
}

/// Anota una operación en la próxima secuencia y la confirma.
fn aplicar(estado: &mut LogNodo, operacion: Operacion) {
    estado.agregar(1, operacion);
    estado.confirmar_hasta(estado.ultima_seq()).unwrap();
}

/// Reserva `cantidad` asientos de la fila `fila` del evento y devuelve el id de la reserva.
fn reservar(estado: &mut LogNodo, evento: u32, fila: u16, cantidad: u16) -> u64 {
    let reserva = estado.ultima_seq() + 1;
    let asientos = (0..cantidad)
        .map(|n| AsientoId::nuevo(0, fila, n))
        .collect();
    aplicar(
        estado,
        Operacion::Reservar {
            id_pedido: format!("p-{reserva}"),
            evento,
            reserva,
            duracion_ms: 1_000,
            asientos,
        },
    );
    reserva
}

/// Empieza la compra de una reserva.
fn preparar(estado: &mut LogNodo, reserva: u64, monto: u64) {
    aplicar(
        estado,
        Operacion::Preparar {
            reserva,
            operacion_id: format!("op-{reserva}"),
            email: "a@b.c".to_string(),
            monto,
            en_ms: 0,
        },
    );
}

/// Lleva una reserva por la compra entera: la fase 1, el commit y el fin.
fn vender(estado: &mut LogNodo, reserva: u64, monto: u64) {
    preparar(estado, reserva, monto);
    aplicar(estado, Operacion::Confirmar { reserva, en_ms: 0 });
    aplicar(estado, Operacion::Terminar { reserva });
}

/// Un nodo con tres ventas confirmadas, una reserva liberada, una compra abortada y otra que
/// todavía no se decidió.
fn nodo_con_ventas() -> LogNodo {
    let mut estado = nodo_nuevo();
    let a = reservar(&mut estado, 1, 0, 2);
    vender(&mut estado, a, 3_000);
    let b = reservar(&mut estado, 1, 1, 1);
    vender(&mut estado, b, 1_500);
    let c = reservar(&mut estado, 2, 0, 1);
    vender(&mut estado, c, 700);
    let liberada = reservar(&mut estado, 1, 2, 3);
    aplicar(
        &mut estado,
        Operacion::Liberar {
            reserva: liberada,
            motivo: MotivoLiberacion::Cancelado,
        },
    );
    let abortada = reservar(&mut estado, 1, 3, 2);
    preparar(&mut estado, abortada, 8_888);
    aplicar(&mut estado, Operacion::Abortar { reserva: abortada });
    aplicar(&mut estado, Operacion::Terminar { reserva: abortada });
    let sin_decidir = reservar(&mut estado, 2, 1, 2);
    preparar(&mut estado, sin_decidir, 9_999);
    estado
}

/// Lo que tiene que dar el reporte de `nodo_con_ventas`.
fn esperado() -> Reporte {
    let mut reporte = Reporte::default();
    reporte.por_evento.insert(
        1,
        ResumenVentas {
            entradas: 3,
            ingresos: 4_500,
        },
    );
    reporte.por_evento.insert(
        2,
        ResumenVentas {
            entradas: 1,
            ingresos: 700,
        },
    );
    reporte
}

/// Escribe el log del nodo en un archivo, con el mismo formato que usa el nodo en disco: las
/// entradas y, al final, el registro de commit.
fn escribir_log(estado: &LogNodo, ruta: &str) {
    let mut texto: String = estado
        .desde(1, usize::MAX)
        .iter()
        .map(|entrada| format!("{} {} {}\n", entrada.seq, entrada.epoca, entrada.operacion))
        .collect();
    texto.push_str(&format!("COMMIT {}\n", estado.confirmado()));
    fs::write(ruta, texto).unwrap();
}

#[test]
fn el_hilo_cuenta_solo_lo_confirmado_con_cualquier_tamano_de_lote() {
    let estado = Mutex::new(nodo_con_ventas());
    for lote in [1, 2, 7, usize::MAX] {
        assert_eq!(reporte_en_hilo::generar(&estado, lote), esperado());
    }
}

#[test]
fn leer_el_archivo_da_el_mismo_reporte_que_el_hilo() {
    let estado = nodo_con_ventas();
    let ruta = ruta("igual");
    escribir_log(&estado, &ruta);
    let desde_archivo = reporte_desde_archivo::generar(&ruta).unwrap();
    fs::remove_file(&ruta).unwrap();
    assert_eq!(desde_archivo, esperado());
    assert_eq!(
        desde_archivo,
        reporte_en_hilo::generar(&Mutex::new(estado), 3)
    );
}

#[test]
fn un_nodo_sin_ventas_da_un_reporte_vacio() {
    let estado = Mutex::new(nodo_nuevo());
    assert_eq!(reporte_en_hilo::generar(&estado, 10), Reporte::default());
}

#[test]
fn lo_anotado_sin_confirmar_no_entra_en_ningun_reporte() {
    // una venta completa confirmada y otra igual que quedó anotada después del último commit
    let mut estado = nodo_nuevo();
    let a = reservar(&mut estado, 1, 0, 2);
    vender(&mut estado, a, 3_000);
    let confirmado = estado.confirmado();
    let b = estado.ultima_seq() + 1;
    for operacion in [
        Operacion::Reservar {
            id_pedido: format!("p-{b}"),
            evento: 1,
            reserva: b,
            duracion_ms: 1_000,
            asientos: vec![AsientoId::nuevo(0, 1, 0)],
        },
        Operacion::Preparar {
            reserva: b,
            operacion_id: "op-sin-confirmar".to_string(),
            email: "a@b.c".to_string(),
            monto: 999,
            en_ms: 0,
        },
        Operacion::Confirmar {
            reserva: b,
            en_ms: 0,
        },
        Operacion::Terminar { reserva: b },
    ] {
        estado.agregar(1, operacion);
    }
    assert_eq!(estado.confirmado(), confirmado);
    let mut esperado = Reporte::default();
    esperado.por_evento.insert(
        1,
        ResumenVentas {
            entradas: 2,
            ingresos: 3_000,
        },
    );
    let ruta = ruta("sin-confirmar");
    escribir_log(&estado, &ruta);
    let desde_archivo = reporte_desde_archivo::generar(&ruta).unwrap();
    fs::remove_file(&ruta).unwrap();
    assert_eq!(desde_archivo, esperado);
    assert_eq!(reporte_en_hilo::generar(&Mutex::new(estado), 2), esperado);
}

#[test]
fn una_entrada_reemplazada_en_el_archivo_no_se_cuenta() {
    // el nodo anotó una venta en la seq 3, la descartó para seguir a otro líder y en su lugar
    // quedó otra cosa: el archivo tiene las dos líneas y vale la última
    let ruta = ruta("reemplazada");
    fs::write(
        &ruta,
        "1 1 RESERVAR p-1 1 1 1000 0-0-0\n2 1 PREPARAR 1 op-1 a@b.c 500 0\n\
         3 1 CONFIRMAR 1 0\nEPOCA 5\n3 5 VACIA\nCOMMIT 3\n",
    )
    .unwrap();
    let resultado = reporte_desde_archivo::generar(&ruta);
    fs::remove_file(&ruta).unwrap();
    assert_eq!(resultado.unwrap(), Reporte::default());
}

#[test]
fn un_log_con_una_linea_rota_no_da_reporte() {
    let ruta = ruta("roto");
    fs::write(&ruta, "1 1 TERMINAR 1\nesto no es una entrada\n").unwrap();
    let resultado = reporte_desde_archivo::generar(&ruta);
    fs::remove_file(&ruta).unwrap();
    let error = resultado.unwrap_err();
    assert!(error.contains("línea 2"), "{error}");
}

#[test]
fn el_texto_del_reporte_tiene_una_linea_por_evento() {
    assert_eq!(
        esperado().texto(),
        "evento=1 entradas=3 ingresos=4500\nevento=2 entradas=1 ingresos=700\n"
    );
}
