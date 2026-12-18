//! Tests del estado replicado: la compra recorre sus estados en orden, cada paso deja
//! el inventario como corresponde y ninguna transición fuera de orden cambia nada.

use inventario::asiento_id::AsientoId;
use inventario::estado_asiento::EstadoAsiento;
use inventario::evento::Evento;
use inventario::reserva_id::ReservaId;
use inventario::zona::Zona;
use nodo::error_aplicar::ErrorAplicar;
use nodo::estado_replicado::EstadoReplicado;
use nodo::estado_reserva::EstadoReserva;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::operacion::Operacion;

/// Estado con un evento de una fila de cinco asientos.
fn estado() -> EstadoReplicado {
    EstadoReplicado::nuevo(vec![Evento::nuevo(7, "Prueba", vec![Zona::nueva(1, 5)])])
}

/// Asiento `numero` de la única fila.
fn asiento(numero: u16) -> AsientoId {
    AsientoId::nuevo(0, 0, numero)
}

/// `RESERVAR` de los asientos 0 y 1 con id `reserva`.
fn reservar(reserva: u64, duracion_ms: u64) -> Operacion {
    Operacion::Reservar {
        id_pedido: format!("p-{reserva}"),
        evento: 7,
        reserva,
        duracion_ms,
        asientos: vec![asiento(0), asiento(1)],
    }
}

/// `PREPARAR` de la reserva con un `operacion_id` dado.
fn preparar(reserva: u64, operacion_id: &str) -> Operacion {
    Operacion::Preparar {
        reserva,
        operacion_id: operacion_id.to_string(),
        email: "ana@mail.com".to_string(),
        monto: 1_000,
        en_ms: 0,
    }
}

/// `CONFIRMAR` de la reserva.
fn confirmar(reserva: u64) -> Operacion {
    Operacion::Confirmar { reserva, en_ms: 0 }
}

/// Lo que da aplicar una operación que no vale en el estado en que está la reserva 1.
fn invalido(estado: EstadoReserva) -> Result<(), ErrorAplicar> {
    Err(ErrorAplicar::EstadoInvalido { reserva: 1, estado })
}

#[test]
fn una_compra_completa_termina_con_los_asientos_vendidos() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Reservada);
    assert_eq!(
        estado.evento(7).unwrap().estado(asiento(0)),
        Some(EstadoAsiento::Reservado(ReservaId(1)))
    );

    // la fase 1 no toca los asientos: siguen retenidos por la reserva
    estado.aplicar(&preparar(1, "op-1")).unwrap();
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Preparando);
    assert_eq!(
        estado.reserva(1).unwrap().pago.as_ref().unwrap().email,
        "ana@mail.com"
    );
    assert_eq!(
        estado.evento(7).unwrap().estado(asiento(0)),
        Some(EstadoAsiento::Reservado(ReservaId(1)))
    );
    assert!(!estado.reserva(1).unwrap().falta_terminar);

    // el commit vende los asientos, y a la compra le falta que pagos cobre y mail envíe
    estado.aplicar(&confirmar(1)).unwrap();
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Confirmada);
    assert_eq!(
        estado.evento(7).unwrap().estado(asiento(1)),
        Some(EstadoAsiento::Vendido)
    );
    assert_eq!(estado.evento(7).unwrap().libres(), 3);
    assert!(estado.reserva(1).unwrap().falta_terminar);

    estado.aplicar(&Operacion::Terminar { reserva: 1 }).unwrap();
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Terminada);
    assert!(!estado.reserva(1).unwrap().falta_terminar);
    assert_eq!(
        estado.evento(7).unwrap().estado(asiento(1)),
        Some(EstadoAsiento::Vendido)
    );
}

#[test]
fn liberar_devuelve_los_asientos_y_guarda_el_motivo() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();
    estado
        .aplicar(&Operacion::Liberar {
            reserva: 1,
            motivo: MotivoLiberacion::Vencio,
        })
        .unwrap();
    assert_eq!(
        estado.reserva(1).unwrap().estado,
        EstadoReserva::Cancelada(MotivoLiberacion::Vencio)
    );
    assert_eq!(estado.evento(7).unwrap().libres(), 5);
    assert!(!estado.reserva(1).unwrap().falta_terminar);
}

#[test]
fn una_compra_abortada_libera_los_asientos_y_queda_por_terminar() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();
    estado.aplicar(&preparar(1, "op-1")).unwrap();
    estado.aplicar(&Operacion::Abortar { reserva: 1 }).unwrap();
    let cancelada = EstadoReserva::Cancelada(MotivoLiberacion::Rechazado);
    assert_eq!(estado.reserva(1).unwrap().estado, cancelada);
    assert_eq!(estado.evento(7).unwrap().libres(), 5);
    // los asientos ya están libres, pero falta avisarles el abort a pagos y a mail
    assert!(estado.reserva(1).unwrap().falta_terminar);
    assert_eq!(estado.pendientes(), vec![1]);

    estado.aplicar(&Operacion::Terminar { reserva: 1 }).unwrap();
    assert_eq!(estado.reserva(1).unwrap().estado, cancelada);
    assert!(!estado.reserva(1).unwrap().falta_terminar);
    assert_eq!(estado.pendientes(), Vec::<u64>::new());
    assert_eq!(
        estado.aplicar(&Operacion::Terminar { reserva: 1 }),
        invalido(cancelada)
    );
}

#[test]
fn las_transiciones_fuera_de_orden_fallan_y_no_cambian_nada() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();

    // sin la fase 1 no hay nada que confirmar, abortar ni terminar
    let reservada = invalido(EstadoReserva::Reservada);
    assert_eq!(estado.aplicar(&confirmar(1)), reservada);
    assert_eq!(
        estado.aplicar(&Operacion::Abortar { reserva: 1 }),
        reservada
    );
    assert_eq!(
        estado.aplicar(&Operacion::Terminar { reserva: 1 }),
        reservada
    );
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Reservada);
    assert_eq!(estado.evento(7).unwrap().libres(), 3);

    // una reserva que se está comprando ya no se libera, ni termina antes de decidirse
    estado.aplicar(&preparar(1, "op-1")).unwrap();
    let preparando = invalido(EstadoReserva::Preparando);
    for motivo in [MotivoLiberacion::Vencio, MotivoLiberacion::Cancelado] {
        assert_eq!(
            estado.aplicar(&Operacion::Liberar { reserva: 1, motivo }),
            preparando
        );
    }
    assert_eq!(
        estado.aplicar(&Operacion::Terminar { reserva: 1 }),
        preparando
    );
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Preparando);

    // después del commit no hay vuelta atrás
    estado.aplicar(&confirmar(1)).unwrap();
    let confirmada = invalido(EstadoReserva::Confirmada);
    assert_eq!(
        estado.aplicar(&Operacion::Abortar { reserva: 1 }),
        confirmada
    );
    assert_eq!(estado.aplicar(&confirmar(1)), confirmada);
    assert_eq!(
        estado.aplicar(&Operacion::Liberar {
            reserva: 1,
            motivo: MotivoLiberacion::Vencio,
        }),
        confirmada
    );
    assert_eq!(estado.reserva(1).unwrap().estado, EstadoReserva::Confirmada);
    assert_eq!(estado.evento(7).unwrap().libres(), 3);

    // y una compra termina una sola vez
    estado.aplicar(&Operacion::Terminar { reserva: 1 }).unwrap();
    assert_eq!(
        estado.aplicar(&Operacion::Terminar { reserva: 1 }),
        invalido(EstadoReserva::Terminada)
    );
}

#[test]
fn no_se_reserva_dos_veces_el_mismo_asiento_ni_el_mismo_id() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();
    assert_eq!(
        estado.aplicar(&reservar(1, 500)),
        Err(ErrorAplicar::ReservaYaExiste(1))
    );
    let ocupado = estado.aplicar(&reservar(2, 500));
    assert!(matches!(ocupado, Err(ErrorAplicar::Inventario(_))));
    assert!(estado.reserva(2).is_none());
    assert_eq!(
        estado.aplicar(&Operacion::Reservar {
            id_pedido: "p-3".to_string(),
            evento: 9,
            reserva: 3,
            duracion_ms: 500,
            asientos: vec![asiento(4)],
        }),
        Err(ErrorAplicar::EventoInexistente(9))
    );
}

#[test]
fn un_id_de_pedido_no_puede_crear_dos_reservas() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();
    // otra reserva, con otro id y otros asientos, pero con el id de pedido de la primera
    assert_eq!(
        estado.aplicar(&Operacion::Reservar {
            id_pedido: "p-1".to_string(),
            evento: 7,
            reserva: 2,
            duracion_ms: 500,
            asientos: vec![asiento(2)],
        }),
        Err(ErrorAplicar::PedidoRepetido("p-1".to_string()))
    );
    assert!(estado.reserva(2).is_none());
    assert_eq!(estado.evento(7).unwrap().libres(), 3);
    let (id, reserva) = estado.reserva_por_pedido("p-1").unwrap();
    assert_eq!(id, 1);
    assert_eq!(reserva.asientos, vec![asiento(0), asiento(1)]);
    assert!(estado.reserva_por_pedido("p-2").is_none());
}

#[test]
fn un_operacion_id_no_se_puede_usar_para_dos_reservas() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();
    estado
        .aplicar(&Operacion::Reservar {
            id_pedido: "p-2".to_string(),
            evento: 7,
            reserva: 2,
            duracion_ms: 500,
            asientos: vec![asiento(2)],
        })
        .unwrap();
    estado.aplicar(&preparar(1, "op-1")).unwrap();
    assert_eq!(
        estado.aplicar(&preparar(2, "op-1")),
        Err(ErrorAplicar::OperacionRepetida("op-1".to_string()))
    );
    assert_eq!(estado.reserva(2).unwrap().estado, EstadoReserva::Reservada);
    let (id, reserva) = estado.reserva_por_operacion("op-1").unwrap();
    assert_eq!(id, 1);
    assert_eq!(reserva.estado, EstadoReserva::Preparando);
}

#[test]
fn pendientes_y_reservadas_salen_del_estado_sin_mirar_el_reloj() {
    let mut estado = estado();
    estado.aplicar(&reservar(1, 500)).unwrap();
    estado
        .aplicar(&Operacion::Reservar {
            id_pedido: "p-2".to_string(),
            evento: 7,
            reserva: 2,
            duracion_ms: 900,
            asientos: vec![asiento(2)],
        })
        .unwrap();
    estado
        .aplicar(&Operacion::Reservar {
            id_pedido: "p-3".to_string(),
            evento: 7,
            reserva: 3,
            duracion_ms: 100,
            asientos: vec![asiento(3)],
        })
        .unwrap();
    estado.aplicar(&preparar(3, "op-3")).unwrap();

    // las que pueden vencer son las que siguen solo reservadas, cada una con la duración que
    // trajo su entrada. Cuándo se cumple no está acá: lo cuenta el líder
    assert_eq!(estado.reservadas(), vec![(1, 500), (2, 900)]);
    assert_eq!(estado.pendientes(), vec![3]);

    // confirmada sigue pendiente: falta que pagos cobre y mail envíe
    estado.aplicar(&confirmar(3)).unwrap();
    assert_eq!(estado.pendientes(), vec![3]);
    estado.aplicar(&Operacion::Terminar { reserva: 3 }).unwrap();
    assert_eq!(estado.pendientes(), Vec::<u64>::new());
}
