//! Escenarios de concurrencia y fallas sobre el cluster real: los nodos como procesos, clientes
//! en paralelo y servicios externos que fallan. Al final de cada uno se verifican las propiedades
//! de la consigna sobre lo confirmado en el log en disco: todos los nodos tienen lo mismo, ningún
//! asiento tiene dos dueños, no hay cobro sin la venta anotada y ninguna entrada salió sin cobro.

mod comun;

use comun::cluster::Cluster;
use comun::historial::Historial;
use comun::mock_mail::MockMail;
use comun::mock_pagos::MockPagos;
use nodo::estado_reserva::EstadoReserva;
use nodo::motivo_liberacion::MotivoLiberacion;
use nodo::respuesta::Respuesta;
use std::collections::HashSet;
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, Instant};

/// Duración de las reservas en los escenarios donde no importa: no vencen durante el test.
const SIN_VENCER: u64 = 60_000;
/// Cuánto se espera a que las compras que quedaron a medias terminen.
const PACIENCIA: Duration = Duration::from_secs(20);

/// Espera a que no quede ninguna compra a medias y verifica las propiedades de consistencia
/// sobre el log común de todos los nodos.
fn verificar(cluster: &Cluster, pagos: &MockPagos, mail: &MockMail) -> Historial {
    let inicio = Instant::now();
    let historial = loop {
        let historial = Historial::desde_log(&cluster.log_comun());
        if historial.a_medias().is_empty() {
            break historial;
        }
        assert!(
            inicio.elapsed() < PACIENCIA,
            "quedaron compras a medias: {:?}",
            historial.a_medias()
        );
        thread::sleep(Duration::from_millis(200));
    };
    let problemas = historial.problemas(&pagos.cobradas(), &pagos.rechazadas(), &mail.enviadas());
    assert!(
        problemas.is_empty(),
        "violaciones de consistencia ({:?}): {problemas:#?}",
        historial.resumen()
    );
    historial
}

#[test]
fn muchos_clientes_por_los_mismos_asientos_no_sobrevenden() {
    let _turno = comun::en_serie();
    let base = 21_000;
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::ZERO);
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Chico 4x10\n", SIN_VENCER);
    cluster.esperar_lider();

    // doce clientes piden de a tres asientos hasta que no queda lugar
    let asientos: Vec<_> = thread::scope(|s| {
        let hilos: Vec<_> = (0..12)
            .map(|_| {
                s.spawn(|| {
                    let mut asientos = Vec::new();
                    while let Respuesta::Reserva {
                        asientos: nuevos, ..
                    } = cluster.con_lider(&format!("RESERVAR {} 1 3", cluster.id_pedido()))
                    {
                        asientos.extend(nuevos);
                    }
                    asientos
                })
            })
            .collect();
        hilos.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let distintos: HashSet<_> = asientos.iter().collect();
    assert_eq!(
        distintos.len(),
        asientos.len(),
        "se entregó un asiento dos veces"
    );
    // 40 asientos en reservas de 3: entran 13 y sobra 1
    assert_eq!(asientos.len(), 39);
    match cluster.con_lider("ASIENTOS 1") {
        Respuesta::Asientos(libres) => assert_eq!(libres.len(), 1),
        otra => panic!("respuesta inesperada a ASIENTOS: {otra}"),
    }
    let historial = verificar(&cluster, &pagos, &mail);
    assert_eq!(historial.reservas().len(), 13);
}

#[test]
fn con_pagos_y_mail_fallando_y_el_lider_caido_no_hay_cobros_sin_entrada() {
    let _turno = comun::en_serie();
    let base = 21_100;
    // uno de cada tres mensajes a pagos y a mail falla, y una de cada cuatro compras se rechaza
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 3, 4, Duration::ZERO);
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 3);
    let cluster = Cluster::levantar(base, "1 Grande 20x50\n", SIN_VENCER);
    let lider = cluster.esperar_lider();

    // seis clientes compran mientras se cae el líder y después vuelve
    let reservas: Vec<u64> = thread::scope(|s| {
        let hilos: Vec<_> = (0..6)
            .map(|c| {
                let cluster = &cluster;
                s.spawn(move || {
                    (0..6)
                        .filter_map(|i| {
                            let reserva = cluster.reservar(1 + i % 2)?;
                            cluster.comprar(reserva, &format!("op-{c}-{i}"));
                            Some(reserva)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        thread::sleep(Duration::from_millis(300));
        cluster.matar(lider);
        thread::sleep(Duration::from_millis(1_000));
        cluster.arrancar(lider);
        hilos.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    cluster.esperar_terminadas(&reservas);

    let historial = verificar(&cluster, &pagos, &mail);
    assert!(
        !pagos.rechazadas().is_empty(),
        "el escenario tenía que incluir rechazos: {:?}",
        historial.resumen()
    );
    assert_eq!(
        pagos.cobradas().len(),
        reservas
            .iter()
            .filter(|r| historial.estado(**r) == Some(EstadoReserva::Terminada))
            .count()
    );
}

#[test]
fn cancelar_mientras_se_compra_no_deja_un_cobro_sin_entrada() {
    let _turno = comun::en_serie();
    let base = 21_200;
    // pagos tarda en contestar, así CANCELAR llega mientras la reserva está en PREPARANDO
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::from_millis(40));
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Final 10x10\n", SIN_VENCER);
    cluster.esperar_lider();

    for i in 0..15 {
        let reserva = cluster.reservar(1).unwrap();
        let largada = Barrier::new(2);
        thread::scope(|s| {
            s.spawn(|| {
                largada.wait();
                cluster.comprar(reserva, &format!("op-{i}"));
            });
            s.spawn(|| {
                largada.wait();
                // a veces antes del COMPRAR, a veces durante la fase 1
                thread::sleep(Duration::from_millis(i * 4));
                cluster.con_lider(&format!("CANCELAR {reserva}"));
            });
        });
    }
    let historial = verificar(&cluster, &pagos, &mail);
    let cancelada = EstadoReserva::Cancelada(MotivoLiberacion::Cancelado);
    for reserva in historial.reservas() {
        let estado = historial.estado(reserva).unwrap();
        assert!(
            estado == EstadoReserva::Terminada || estado == cancelada,
            "la reserva {reserva} terminó {estado}"
        );
    }
}

#[test]
fn comprar_justo_cuando_vence_la_reserva_no_cobra_una_reserva_liberada() {
    let _turno = comun::en_serie();
    let base = 21_300;
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::ZERO);
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Final 10x10\n", 300);
    cluster.esperar_lider();

    thread::scope(|s| {
        for c in 0..6u64 {
            let cluster = &cluster;
            s.spawn(move || {
                for i in 0..5u64 {
                    let Some(reserva) = cluster.reservar(1) else {
                        continue;
                    };
                    // entre 250 y 350 ms: unas antes del vencimiento y otras después
                    thread::sleep(Duration::from_millis(250 + (c * 5 + i) * 17 % 100));
                    cluster.comprar(reserva, &format!("op-{c}-{i}"));
                }
            });
        }
    });
    // el líder vence lo que quedó sin comprar en su próxima revisión, cada dos segundos
    thread::sleep(Duration::from_millis(2_500));
    let historial = verificar(&cluster, &pagos, &mail);
    let vencida = EstadoReserva::Cancelada(MotivoLiberacion::Vencio);
    let resumen = historial.resumen();
    for reserva in historial.reservas() {
        let estado = historial.estado(reserva).unwrap();
        assert!(
            estado == EstadoReserva::Terminada || estado == vencida,
            "la reserva {reserva} terminó {estado} ({resumen:?})"
        );
    }
    assert!(
        resumen.contains_key("TERMINADA") && resumen.contains_key("CANCELADA VENCIO"),
        "el escenario tenía que tener compras de los dos lados del vencimiento: {resumen:?}"
    );
}

#[test]
fn una_replica_que_despierta_de_una_pausa_no_toma_el_liderazgo() {
    let _turno = comun::en_serie();
    let base = 21_400;
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::ZERO);
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Final 10x10\n", SIN_VENCER);
    let lider = cluster.esperar_lider();

    // varias veces: el error que cubre dependía de qué hilo corría primero al despertar
    for (vuelta, replica) in [1, 2, 3, 1, 2, 3]
        .into_iter()
        .filter(|r| *r != lider)
        .enumerate()
    {
        cluster.senal(replica, "STOP");
        for _ in 0..5 {
            cluster.reservar(1).unwrap();
        }
        // congelada más que el umbral de caída: al despertar, todos le parecen caídos
        thread::sleep(Duration::from_millis(600));
        cluster.senal(replica, "CONT");
        thread::sleep(Duration::from_millis(800));
        assert_eq!(
            cluster.lideres(),
            vec![lider],
            "vuelta {vuelta}: la réplica {replica} despertó y cambió el líder"
        );
        assert!(
            matches!(
                cluster.pedir(lider, &format!("RESERVAR {} 1 1", cluster.id_pedido())),
                Ok(Respuesta::Reserva { .. })
            ),
            "vuelta {vuelta}: el cluster no puede escribir después de que despertó la réplica {replica}"
        );
    }
    verificar(&cluster, &pagos, &mail);
}

#[test]
fn si_se_reinicia_todo_el_cluster_las_compras_a_medias_terminan() {
    let _turno = comun::en_serie();
    let base = 21_500;
    // pagos tarda medio segundo en contestar cada mensaje y rechaza la tercera operación
    let pagos = MockPagos::levantar(
        Cluster::puerto_pagos(base),
        0,
        3,
        Duration::from_millis(500),
    );
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Final 10x10\n", SIN_VENCER);
    let lider = cluster.esperar_lider();
    let reservas: Vec<u64> = (0..4).map(|_| cluster.reservar(2).unwrap()).collect();
    let comprar = |i: usize| {
        let linea = format!("COMPRAR {} op-{i} a@mail.com 1000", reservas[i]);
        cluster.pedir(lider, &linea)
    };

    thread::scope(|s| {
        // tres compras a la vez: dos se confirman y a una pagos la rechaza
        let decididas: Vec<_> = (0..3).map(|i| s.spawn(move || comprar(i))).collect();
        // la cuarta empieza más tarde: cuando las otras tengan su respuesta, a esta pagos
        // todavía no le contestó el PREPARE
        thread::sleep(Duration::from_millis(250));
        s.spawn(move || comprar(3));
        let mut confirmadas = 0;
        let mut abortadas = 0;
        for compra in decididas {
            match compra.join().unwrap() {
                Ok(Respuesta::Reserva {
                    estado: EstadoReserva::Confirmada,
                    ..
                }) => confirmadas += 1,
                Ok(Respuesta::Rechazado(motivo))
                    if motivo == "compra abortada: pagos contestó RECHAZADO" =>
                {
                    abortadas += 1
                }
                otra => panic!("la compra tenía que quedar decidida: {otra:?}"),
            }
        }
        assert_eq!((confirmadas, abortadas), (2, 1));
        // los clientes ya tienen su respuesta y pagos todavía no contestó el COMMIT ni el
        // ABORT: se caen los tres nodos, el líder primero
        cluster.matar(lider);
        for id in (1..=3).filter(|id| *id != lider) {
            cluster.matar(id);
        }
    });

    // en el disco del que era líder quedó una compra en cada punto del camino
    let antes = Historial::desde_log(&cluster.log(lider));
    assert_eq!(antes.a_medias(), reservas);
    assert_eq!(
        antes.resumen(),
        [
            ("CANCELADA RECHAZADO".to_string(), 1),
            ("CONFIRMADA".to_string(), 2),
            ("PREPARANDO".to_string(), 1)
        ]
        .into()
    );

    // vuelven los nodos con lo que tenían en disco, y el que atiende sigue cada compra desde
    // donde estaba: repite el PREPARE de una, el COMMIT de dos y el ABORT de la otra
    for id in 1..=3 {
        cluster.arrancar(id);
    }
    cluster.esperar_lider();
    let historial = verificar(&cluster, &pagos, &mail);
    assert_eq!(
        historial.resumen(),
        [
            ("CANCELADA RECHAZADO".to_string(), 1),
            ("TERMINADA".to_string(), 3)
        ]
        .into()
    );
    assert_eq!(pagos.cobradas().len(), 3);
    assert_eq!(mail.enviadas().len(), 6);
}

#[test]
fn si_pagos_no_contesta_el_prepare_la_compra_se_aborta_y_los_asientos_se_liberan() {
    let _turno = comun::en_serie();
    let base = 21_900;
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::ZERO);
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Chico 2x2\n", SIN_VENCER);
    cluster.esperar_lider();
    let reserva = cluster.reservar(4).unwrap();

    // con pagos caído vence la espera del PREPARE, la compra se aborta y al cliente se le
    // contesta el rechazo
    pagos.poner_disponible(false);
    let compra = format!("COMPRAR {reserva} op-1 a@mail.com 1000");
    assert_eq!(
        cluster.con_lider(&compra),
        Respuesta::Rechazado("compra abortada: pagos no contestó a tiempo".to_string())
    );
    match cluster.con_lider("ASIENTOS 1") {
        Respuesta::Asientos(libres) => assert_eq!(libres.len(), 4),
        otra => panic!("respuesta inesperada a ASIENTOS: {otra}"),
    }
    // repetir el COMPRAR devuelve cómo quedó la reserva, sin empezar otra compra
    let abortada = EstadoReserva::Cancelada(MotivoLiberacion::Rechazado);
    assert!(
        matches!(cluster.con_lider(&compra), Respuesta::Reserva { estado, .. } if estado == abortada),
        "la reserva tenía que quedar cancelada"
    );
    // mail había guardado las entradas, y el ABORT no pudo salir: va primero a pagos
    let log = cluster.log_comun();
    assert_eq!(Historial::desde_log(&log).a_medias(), vec![reserva]);

    // cuando pagos vuelve recibe el ABORT, que el líder sigue repitiendo, y la compra termina
    pagos.poner_disponible(true);
    let historial = verificar(&cluster, &pagos, &mail);
    assert_eq!(historial.estado(reserva), Some(abortada));
    assert!(pagos.cobradas().is_empty());
    assert!(mail.enviadas().is_empty());
}

#[test]
fn si_mail_no_contesta_el_commit_la_venta_queda_hecha_y_termina_cuando_vuelve() {
    let _turno = comun::en_serie();
    let base = 22_100;
    // pagos tarda en contestar, así mail se puede caer después de decir READY
    let pagos = MockPagos::levantar(
        Cluster::puerto_pagos(base),
        0,
        0,
        Duration::from_millis(300),
    );
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Final 10x10\n", SIN_VENCER);
    cluster.esperar_lider();
    let reserva = cluster.reservar(2).unwrap();

    let respuesta = thread::scope(|s| {
        let compra =
            s.spawn(|| cluster.con_lider(&format!("COMPRAR {reserva} op-1 a@mail.com 1000")));
        thread::sleep(Duration::from_millis(150));
        mail.poner_disponible(false);
        compra.join().unwrap()
    });
    // los dos dijeron READY: al cliente se le contesta con la venta hecha
    let Respuesta::Reserva {
        estado: EstadoReserva::Confirmada,
        asientos,
        ..
    } = respuesta
    else {
        panic!("la compra tenía que quedar confirmada: {respuesta}");
    };

    // pagos cobra, y como mail no contesta la compra no termina ni sale ninguna entrada
    thread::sleep(Duration::from_millis(3_000));
    assert_eq!(pagos.cobradas(), HashSet::from(["op-1".to_string()]));
    assert!(mail.enviadas().is_empty());
    assert_eq!(cluster.estado_de(reserva), EstadoReserva::Confirmada);
    // la entrada ya vale: la venta está hecha
    let entrada = format!("{reserva}-{}", asientos[0]);
    assert_eq!(
        cluster.con_lider(&format!("VALIDAR val-1 {entrada}")),
        Respuesta::Ok
    );

    // cuando mail vuelve recibe el COMMIT y la compra termina
    mail.poner_disponible(true);
    cluster.esperar_terminadas(&[reserva]);
    assert_eq!(cluster.estado_de(reserva), EstadoReserva::Terminada);
    let historial = verificar(&cluster, &pagos, &mail);
    assert_eq!(historial.estado(reserva), Some(EstadoReserva::Terminada));
    assert_eq!(mail.enviadas().len(), 2);
    assert!(mail.enviadas().contains(&entrada));
}

#[test]
fn con_cinco_nodos_una_escritura_necesita_que_confirmen_dos_replicas() {
    let _turno = comun::en_serie();
    let base = 21_600;
    let _pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::ZERO);
    let _mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar_con(5, base, "1 Chico 4x10\n", SIN_VENCER);
    let lider = cluster.esperar_lider();
    let replicas: Vec<u32> = (1..=5).filter(|id| *id != lider).collect();

    // con dos réplicas caídas quedan tres nodos de cinco: sigue habiendo mayoría
    cluster.matar(replicas[0]);
    cluster.matar(replicas[1]);
    thread::sleep(Duration::from_millis(600));
    let Ok(Respuesta::Reserva { id: primera, .. }) = cluster.pedir(lider, "RESERVAR con-tres 1 2")
    else {
        panic!("con tres nodos de cinco se tenía que poder reservar");
    };

    // con tres caídas quedan dos de cinco. La escritura que llega antes de que el líder lo
    // note queda anotada, pero no junta la mayoría: el cliente recibe SIN_QUORUM
    cluster.matar(replicas[2]);
    assert_eq!(
        cluster.pedir(lider, "RESERVAR con-dos 1 2"),
        Ok(Respuesta::SinQuorum)
    );
    // el líder dejó de serlo, y con dos nodos de cinco nadie puede asumir
    thread::sleep(Duration::from_millis(1_500));
    assert_eq!(cluster.lideres(), Vec::<u32>::new());
    assert_eq!(
        cluster.pedir(lider, "RESERVAR sin-lider 1 2"),
        Ok(Respuesta::NoLider(None))
    );
    // en el disco del que era líder está confirmado lo de antes y nada más: su entrada vacía y
    // la primera reserva
    let confirmado = cluster.log(lider);
    assert_eq!(confirmado.len(), 2, "{confirmado:?}");

    // vuelve una réplica y hay mayoría otra vez. La escritura que había quedado anotada estaba
    // en los dos nodos que siguieron vivos, así que el que asume la tiene y la confirma
    cluster.arrancar(replicas[2]);
    cluster.esperar_lider();
    assert_eq!(cluster.estado_de(primera), EstadoReserva::Reservada);
    assert_eq!(cluster.estado_de(primera + 1), EstadoReserva::Reservada);

    // el cliente que recibió SIN_QUORUM no sabe nada de esto: repite su pedido con el mismo id.
    // Quien atiende ahora reconoce el id y le devuelve la reserva que había quedado, sin crear
    // otra, aunque no sea el nodo que la decidió
    let Respuesta::Reserva { id: repetida, .. } = cluster.con_lider("RESERVAR con-dos 1 2") else {
        panic!("el reintento tenía que devolver la reserva");
    };
    assert_eq!(repetida, primera + 1);
    let reservas = cluster
        .log(cluster.esperar_lider())
        .iter()
        .filter(|linea| linea.contains(" RESERVAR "))
        .count();
    assert_eq!(reservas, 2);
}

#[test]
fn una_escritura_sin_la_mayoria_queda_anotada_y_se_confirma_cuando_la_mayoria_vuelve() {
    let _turno = comun::en_serie();
    let base = 21_700;
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::ZERO);
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Final 10x10\n", SIN_VENCER);
    let lider = cluster.esperar_lider();
    let replicas: Vec<u32> = (1..=3).filter(|id| *id != lider).collect();
    let (congelada, caida) = (replicas[0], replicas[1]);
    assert!(matches!(
        cluster.pedir(lider, "RESERVAR primera 1 1"),
        Ok(Respuesta::Reserva { .. })
    ));

    // una réplica caída y la otra congelada justo antes de la escritura: el mensaje del líder
    // le queda sin leer
    cluster.matar(caida);
    thread::sleep(Duration::from_millis(600));
    cluster.senal(congelada, "STOP");
    assert_eq!(
        cluster.pedir(lider, "RESERVAR incierta 1 2"),
        Ok(Respuesta::SinQuorum),
        "sin una mayoría que conteste, la escritura no puede confirmarse"
    );
    // sin mayoría el líder deja de serlo: no atiende ni las lecturas
    thread::sleep(Duration::from_millis(400));
    assert_eq!(
        cluster.pedir(lider, "EVENTOS"),
        Ok(Respuesta::NoLider(None))
    );

    // la réplica despierta, lee lo que tenía sin leer y con los dos nodos hay mayoría otra vez
    cluster.senal(congelada, "CONT");
    let Respuesta::Reserva { id: tercera, .. } = cluster.con_lider("RESERVAR tercera 1 3") else {
        panic!("con la mayoría de vuelta se tenía que poder reservar");
    };
    // quien recibió SIN_QUORUM repite el pedido con el mismo id y recibe la reserva que quedó
    let Respuesta::Reserva { id: incierta, .. } = cluster.con_lider("RESERVAR incierta 1 2") else {
        panic!("el reintento tenía que devolver la reserva que había quedado anotada");
    };

    // vuelve la caída y los tres logs son el mismo. La reserva de dos asientos quedó, en la
    // secuencia que tenía: ninguna otra operación ocupó su lugar
    cluster.arrancar(caida);
    let historial = verificar(&cluster, &pagos, &mail);
    let reservas = historial.reservas();
    assert_eq!(reservas.len(), 3, "{reservas:?}");
    assert_eq!(reservas[1], incierta);
    assert_eq!(reservas[2], tercera);
    let log = cluster.log_comun();
    let asientos_de = |reserva: u64| {
        log.iter()
            .find(|linea| linea.starts_with(&format!("{reserva} RESERVAR ")))
            .map(|linea| linea.split_whitespace().count() - 6)
    };
    assert_eq!(asientos_de(reservas[1]), Some(2));
    assert_eq!(asientos_de(tercera), Some(3));
}

#[test]
fn un_lider_que_estuvo_detenido_vuelve_como_replica_del_que_lo_reemplazo() {
    let _turno = comun::en_serie();
    let base = 21_800;
    let pagos = MockPagos::levantar(Cluster::puerto_pagos(base), 0, 0, Duration::ZERO);
    let mail = MockMail::levantar(Cluster::puerto_mail(base), 0);
    let cluster = Cluster::levantar(base, "1 Final 10x10\n", SIN_VENCER);
    let viejo = cluster.esperar_lider();
    cluster.reservar(1).unwrap();

    // el líder se congela: los otros dos lo dan por caído y eligen a uno de ellos
    cluster.senal(viejo, "STOP");
    let inicio = std::time::Instant::now();
    let nuevo = loop {
        let lideres: Vec<u32> = (1..=3)
            .filter(|id| *id != viejo)
            .filter(|id| matches!(cluster.pedir(*id, "PING"), Ok(Respuesta::Ok)))
            .collect();
        if let [nuevo] = lideres[..] {
            break nuevo;
        }
        assert!(
            inicio.elapsed() < Duration::from_secs(10),
            "nadie reemplazó al líder detenido"
        );
        thread::sleep(Duration::from_millis(100));
    };
    assert!(matches!(
        cluster.pedir(nuevo, "RESERVAR con-el-nuevo 1 2"),
        Ok(Respuesta::Reserva { .. })
    ));

    // despierta creyéndose líder, pero pasó el umbral sin que nadie le conteste: no atiende
    // con lo que sabía, y enseguida sigue al nuevo
    cluster.senal(viejo, "CONT");
    let respuesta = cluster.pedir(viejo, "EVENTOS");
    assert!(
        matches!(respuesta, Ok(Respuesta::NoLider(_))),
        "el líder que estuvo detenido contestó como si nada: {respuesta:?}"
    );
    thread::sleep(Duration::from_millis(800));
    assert_eq!(cluster.lideres(), vec![nuevo]);
    let historial = verificar(&cluster, &pagos, &mail);
    assert_eq!(historial.reservas().len(), 2);
}
