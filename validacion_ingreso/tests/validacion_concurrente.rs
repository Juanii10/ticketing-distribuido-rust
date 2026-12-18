//! Tests de concurrencia: ninguna entrada puede ser aceptada más de una vez.

use std::sync::Arc;
use std::thread;
use validacion_ingreso::almacen_actores::AlmacenActores;
use validacion_ingreso::almacen_entradas::AlmacenEntradas;
use validacion_ingreso::almacen_global::AlmacenGlobal;
use validacion_ingreso::almacen_particionado::AlmacenParticionado;
use validacion_ingreso::resultado_validacion::ResultadoValidacion;

/// Genera los ids `e0`, `e1`, ... hasta `cantidad`.
fn generar_ids(cantidad: usize) -> Vec<String> {
    (0..cantidad).map(|i| format!("e{i}")).collect()
}

/// Lanza `hilos` hilos que validan todos los `ids` y devuelve cuántas validaciones fueron aceptadas.
fn contar_aceptadas(almacen: Arc<dyn AlmacenEntradas>, hilos: usize, ids: Vec<String>) -> usize {
    let ids = Arc::new(ids);
    let handles: Vec<_> = (0..hilos)
        .map(|_| {
            let almacen = Arc::clone(&almacen);
            let ids = Arc::clone(&ids);
            thread::spawn(move || {
                ids.iter()
                    .filter(|id| almacen.validar(id) == ResultadoValidacion::Aceptada)
                    .count()
            })
        })
        .collect();
    handles
        .into_iter()
        .map(|handle| handle.join().expect("hilo"))
        .sum()
}

/// Lanza `tareas` tareas de Tokio que validan todos los `ids` con `validar_desde_tarea`, como lo
/// hace el servidor, y devuelve cuántas validaciones fueron aceptadas.
fn contar_aceptadas_desde_tareas<A: AlmacenEntradas + 'static>(
    almacen: &Arc<A>,
    tareas: usize,
    ids: Vec<String>,
) -> usize {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .build()
        .expect("runtime");
    let ids = Arc::new(ids);
    runtime.block_on(async {
        let handles: Vec<_> = (0..tareas)
            .map(|_| {
                let almacen = Arc::clone(almacen);
                let ids = Arc::clone(&ids);
                tokio::spawn(async move {
                    let mut aceptadas = 0;
                    for id in ids.iter() {
                        if almacen.validar_desde_tarea(id).await == ResultadoValidacion::Aceptada {
                            aceptadas += 1;
                        }
                    }
                    aceptadas
                })
            })
            .collect();
        let mut aceptadas = 0;
        for handle in handles {
            aceptadas += handle.await.expect("tarea");
        }
        aceptadas
    })
}

/// Las mismas propiedades que `verificar`, validando desde tareas de Tokio.
fn verificar_desde_tareas<A: AlmacenEntradas + 'static>(almacen: A) {
    let almacen = Arc::new(almacen);
    assert_eq!(
        contar_aceptadas_desde_tareas(&almacen, 64, vec!["e0".to_string()]),
        1
    );
    assert_eq!(
        contar_aceptadas_desde_tareas(&almacen, 32, generar_ids(100)),
        99
    );
    assert_eq!(almacen.validar("e5"), ResultadoValidacion::YaUsada);
    assert_eq!(
        almacen.validar("no-existe"),
        ResultadoValidacion::Inexistente
    );
}

/// Comprueba las propiedades de seguridad sobre cualquier estrategia.
fn verificar(almacen: Arc<dyn AlmacenEntradas>) {
    assert_eq!(
        contar_aceptadas(Arc::clone(&almacen), 64, vec!["e0".to_string()]),
        1
    );
    assert_eq!(
        contar_aceptadas(Arc::clone(&almacen), 32, generar_ids(100)),
        99
    );
    assert_eq!(almacen.validar("e5"), ResultadoValidacion::YaUsada);
    assert_eq!(
        almacen.validar("no-existe"),
        ResultadoValidacion::Inexistente
    );
}

/// El lock global acepta cada entrada una sola vez.
#[test]
fn almacen_global_acepta_una_sola_vez() {
    verificar(Arc::new(AlmacenGlobal::nuevo(generar_ids(100))));
}

/// El mapa particionado acepta cada entrada una sola vez.
#[test]
fn almacen_particionado_acepta_una_sola_vez() {
    verificar(Arc::new(AlmacenParticionado::nuevo(generar_ids(100), 16)));
}

/// El actor por puerta acepta cada entrada una sola vez.
#[test]
fn almacen_actores_acepta_una_sola_vez() {
    verificar(Arc::new(AlmacenActores::nuevo(generar_ids(100), 8)));
}

/// Con una sola puerta todo pasa por un único actor y sigue aceptando cada entrada una vez.
#[test]
fn almacen_actores_con_una_sola_puerta_acepta_una_sola_vez() {
    verificar(Arc::new(AlmacenActores::nuevo(generar_ids(100), 1)));
}

/// Desde tareas de Tokio, como en el servidor, cada estrategia acepta cada entrada una sola vez.
/// Para el actor es el camino en que la tarea espera la respuesta con `.await`.
#[test]
fn desde_tareas_de_tokio_se_acepta_una_sola_vez() {
    verificar_desde_tareas(AlmacenGlobal::nuevo(generar_ids(100)));
    verificar_desde_tareas(AlmacenParticionado::nuevo(generar_ids(100), 16));
    verificar_desde_tareas(AlmacenActores::nuevo(generar_ids(100), 8));
    verificar_desde_tareas(AlmacenActores::nuevo(generar_ids(100), 1));
}

/// Soltar el almacén cierra los buzones y termina los hilos de los actores: si no lo hiciera,
/// este test se quedaría esperando para siempre.
#[test]
fn soltar_el_almacen_de_actores_termina_sus_hilos() {
    for _ in 0..50 {
        let almacen = AlmacenActores::nuevo(generar_ids(10), 4);
        assert_eq!(almacen.validar("e1"), ResultadoValidacion::Aceptada);
    }
}
