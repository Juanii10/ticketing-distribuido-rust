//! Tests de los reportes impositivos: el diario de ventas concretadas y el mensual de pagos
//! por estado final, desde las operaciones y desde el proceso `reporte_log` sobre un archivo.

use inventario::asiento_id::AsientoId;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;
use reportes::estado_pago::EstadoPago;
use reportes::fecha::Fecha;
use reportes::mes::Mes;
use reportes::reporte_diario::ReporteDiario;
use reportes::reporte_pagos::ReportePagos;
use reportes::total_pagos::TotalPagos;
use std::fs;
use std::process::Command;

/// 2026-11-23 12:00:00 UTC.
const DIA_23: u64 = 1_795_435_200_000;
/// 2026-11-22 23:59:59.999 UTC, el último instante del día anterior.
const FIN_DIA_22: u64 = 1_795_391_999_999;
/// 2026-10-31 23:59:59 UTC, el último segundo de octubre.
const FIN_OCTUBRE: u64 = 1_793_491_199_000;
/// 2026-12-01 00:00:00 UTC, el primer instante de diciembre.
const INICIO_DICIEMBRE: u64 = 1_796_083_200_000;

/// `RESERVAR` de `cantidad` asientos de un evento.
fn reservar(reserva: u64, evento: u32, cantidad: u16) -> Operacion {
    Operacion::Reservar {
        id_pedido: format!("p-{reserva}"),
        evento,
        reserva,
        duracion_ms: 300_000,
        asientos: (0..cantidad)
            .map(|n| AsientoId::nuevo(0, reserva as u16, n))
            .collect(),
    }
}

/// `PREPARAR` de una reserva en un instante.
fn preparar(reserva: u64, monto: u64, en_ms: u64) -> Operacion {
    Operacion::Preparar {
        reserva,
        operacion_id: format!("op-{reserva}"),
        email: "a@b.c".to_string(),
        monto,
        en_ms,
    }
}

/// Una compra completa: reservada, empezada en `cobro_ms`, confirmada en `venta_ms` y terminada.
fn compra(
    reserva: u64,
    evento: u32,
    cantidad: u16,
    monto: u64,
    cobro_ms: u64,
    venta_ms: u64,
) -> Vec<Operacion> {
    vec![
        reservar(reserva, evento, cantidad),
        preparar(reserva, monto, cobro_ms),
        Operacion::Confirmar {
            reserva,
            en_ms: venta_ms,
        },
        Operacion::Terminar { reserva },
    ]
}

#[test]
fn las_fechas_se_calculan_bien_en_utc() {
    assert_eq!(Fecha::desde_ms(0).to_string(), "1970-01-01");
    assert_eq!(Fecha::desde_ms(DIA_23).to_string(), "2026-11-23");
    assert_eq!(Fecha::desde_ms(FIN_DIA_22).to_string(), "2026-11-22");
    assert_eq!(Fecha::desde_ms(FIN_DIA_22 + 1).to_string(), "2026-11-23");
    assert_eq!(Fecha::desde_ms(1_709_200_800_000).to_string(), "2024-02-29");
    assert_eq!(Fecha::desde_ms(1_767_222_000_000).to_string(), "2025-12-31");
    assert_eq!(Fecha::ayer(DIA_23).to_string(), "2026-11-22");
    assert_eq!(Fecha::parsear("2026-11-23"), Ok(Fecha::desde_ms(DIA_23)));
    for mal in ["2026-13-01", "2026-11", "hoy", "2026-11-00"] {
        assert!(Fecha::parsear(mal).is_err(), "{mal}");
    }
}

#[test]
fn los_meses_se_calculan_bien() {
    let noviembre = Mes::parsear("2026-11").unwrap();
    assert!(noviembre.contiene(DIA_23));
    assert!(!noviembre.contiene(FIN_OCTUBRE));
    assert!(!noviembre.contiene(INICIO_DICIEMBRE));
    assert!(noviembre.contiene(INICIO_DICIEMBRE - 1));
    assert_eq!(
        Mes::anterior_a(Fecha::desde_ms(DIA_23)).to_string(),
        "2026-10"
    );
    assert_eq!(
        Mes::anterior_a(Fecha::parsear("2027-01-01").unwrap()).to_string(),
        "2026-12"
    );
    assert!(Mes::parsear("2026-00").is_err());
}

#[test]
fn el_reporte_diario_lista_solo_las_ventas_confirmadas_ese_dia() {
    let mut log = Vec::new();
    // confirmada el 22 a último momento: no es del 23
    log.extend(compra(1, 7, 2, 3_000, FIN_DIA_22 - 10, FIN_DIA_22));
    // empezada el 22 pero confirmada el 23: cuenta el día de la confirmación
    log.extend(compra(5, 7, 1, 1_000, FIN_DIA_22 - 5, DIA_23));
    log.extend(compra(9, 8, 3, 4_500, DIA_23, DIA_23 + 1));
    // una abortada y otra que todavía no se decidió: no son ventas concretadas
    log.push(reservar(13, 7, 1));
    log.push(preparar(13, 900, DIA_23));
    log.push(Operacion::Abortar { reserva: 13 });
    log.push(reservar(16, 7, 1));
    log.push(preparar(16, 900, DIA_23));

    let reporte = ReporteDiario::generar(&log, Fecha::parsear("2026-11-23").unwrap());
    let reservas: Vec<u64> = reporte.ventas.iter().map(|v| v.reserva).collect();
    assert_eq!(reservas, vec![5, 9]);
    assert_eq!(reporte.ventas[1].entradas, 3);
    assert_eq!(reporte.ventas[1].monto, 4_500);
    let texto = reporte.texto();
    assert!(
        texto.contains("total evento=7 entradas=1 monto=1000\n"),
        "{texto}"
    );
    assert!(
        texto.contains("total evento=8 entradas=3 monto=4500\n"),
        "{texto}"
    );
    assert!(
        texto.ends_with("total dia ventas=2 entradas=4 monto=5500\n"),
        "{texto}"
    );
}

#[test]
fn una_venta_confirmada_cuenta_aunque_la_compra_no_haya_terminado() {
    // el commit está en el log y falta el fin: pagos todavía no contestó que cobró
    let log = vec![
        reservar(1, 7, 2),
        preparar(1, 3_000, DIA_23),
        Operacion::Confirmar {
            reserva: 1,
            en_ms: DIA_23,
        },
    ];
    let reporte = ReporteDiario::generar(&log, Fecha::parsear("2026-11-23").unwrap());
    assert_eq!(reporte.ventas.len(), 1);
    assert_eq!(reporte.ventas[0].monto, 3_000);
}

#[test]
fn el_reporte_mensual_agrupa_los_pagos_del_mes_por_estado_final() {
    let mut log = Vec::new();
    log.extend(compra(1, 7, 2, 3_000, DIA_23, DIA_23));
    log.extend(compra(5, 7, 1, 1_000, DIA_23, DIA_23));
    // confirmada, y todavía falta que pagos cobre o que mail envíe
    log.push(reservar(9, 7, 1));
    log.push(preparar(9, 700, DIA_23));
    log.push(Operacion::Confirmar {
        reserva: 9,
        en_ms: DIA_23,
    });
    // abortada. Que después termine no la cambia: sigue rechazada
    log.push(reservar(12, 7, 1));
    log.push(preparar(12, 900, DIA_23));
    log.push(Operacion::Abortar { reserva: 12 });
    log.push(Operacion::Terminar { reserva: 12 });
    // pendiente: empezó y todavía no se decidió
    log.push(reservar(15, 7, 1));
    log.push(preparar(15, 400, DIA_23));
    // reservada y vencida sin que la compraran: no es una operación con el procesador
    log.push(reservar(17, 7, 1));
    log.push(Operacion::Liberar {
        reserva: 17,
        motivo: MotivoLiberacion::Vencio,
    });
    // de otros meses: no cuentan en noviembre
    log.extend(compra(20, 7, 1, 50_000, FIN_OCTUBRE, DIA_23));
    log.extend(compra(24, 7, 1, 60_000, INICIO_DICIEMBRE, INICIO_DICIEMBRE));

    let reporte = ReportePagos::generar(&log, Mes::parsear("2026-11").unwrap());
    let total = |cantidad, monto| TotalPagos { cantidad, monto };
    assert_eq!(reporte.por_estado[&EstadoPago::Aprobado], total(2, 4_000));
    assert_eq!(
        reporte.por_estado[&EstadoPago::AprobadoSinTerminar],
        total(1, 700)
    );
    assert_eq!(reporte.por_estado[&EstadoPago::Rechazado], total(1, 900));
    assert_eq!(reporte.por_estado[&EstadoPago::Pendiente], total(1, 400));
    assert_eq!(reporte.por_estado.len(), 4);
    assert!(
        reporte
            .texto()
            .ends_with("total mes operaciones=5 monto=6000\n")
    );
}

#[test]
fn el_proceso_reporte_log_lee_el_log_en_disco() {
    let directorio =
        std::env::temp_dir().join(format!("reportes-impositivos-{}", std::process::id()));
    fs::create_dir_all(&directorio).unwrap();
    let ruta = directorio.join("nodo.log");
    let operaciones = compra(1, 7, 2, 3_000, DIA_23, DIA_23);
    let mut lineas: String = operaciones
        .iter()
        .enumerate()
        .map(|(i, op)| format!("{} 1 {op}\n", i + 1))
        .collect();
    // el registro de commit: sin él las entradas están anotadas pero no confirmadas
    lineas.push_str(&format!("COMMIT {}\n", operaciones.len()));
    fs::write(&ruta, lineas).unwrap();
    let correr = |args: &[&str]| {
        let salida = Command::new(env!("CARGO_BIN_EXE_reporte_log"))
            .args(args)
            .output()
            .unwrap();
        (
            salida.status.success(),
            String::from_utf8_lossy(&salida.stdout).to_string(),
        )
    };
    let ruta = ruta.to_str().unwrap();

    let (ok, diario) = correr(&["diario", ruta, "2026-11-23"]);
    assert!(ok);
    assert!(
        diario.contains("venta reserva=1 evento=7 entradas=2 monto=3000"),
        "{diario}"
    );
    let (ok, mensual) = correr(&["mensual", ruta, "2026-11"]);
    assert!(ok);
    assert!(
        mensual.contains("estado=APROBADO operaciones=1 monto=3000"),
        "{mensual}"
    );
    let (ok, _) = correr(&["diario", ruta, "ayer"]);
    assert!(!ok);
    let (ok, _) = correr(&["semanal", ruta]);
    assert!(!ok);
    let _ = fs::remove_dir_all(&directorio);
}
