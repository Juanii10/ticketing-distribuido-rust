//! Lo que tiene que cumplir toda elección, con cualquiera de los dos algoritmos: termina con un
//! solo coordinador vivo que todos los nodos vivos reconocen, que tiene todo lo confirmado, y
//! nunca hay dos coordinadores en una misma época.

use prototipo_eleccion::algoritmo::Algoritmo;
use prototipo_eleccion::azar::Azar;
use prototipo_eleccion::escenario::Escenario;
use prototipo_eleccion::nodo_anillo::NodoAnillo;
use prototipo_eleccion::nodo_bully::NodoBully;
use prototipo_eleccion::simulador::Simulador;

/// Corre `corridas` veces cada escenario con el algoritmo `A` y falla en la primera que no
/// termina bien, diciendo cuál fue para poder repetirla con `traza`.
fn verificar<A: Algoritmo>(corridas: u64) {
    for n in [3usize, 5, 7, 9] {
        for semilla in 0..corridas {
            let mut casos: Vec<(&str, Escenario)> = vec![
                (
                    "escalonada",
                    Escenario::deteccion_escalonada(n, &mut Azar::nuevo(semilla)),
                ),
                (
                    "simultanea",
                    Escenario::deteccion_simultanea(n, &mut Azar::nuevo(semilla)),
                ),
                (
                    "atrasado",
                    Escenario::arranca_el_mas_atrasado(n, &mut Azar::nuevo(semilla)),
                ),
            ];
            if n >= 5 {
                casos.push((
                    "uno-mas",
                    Escenario::caidos_de_mas(n, 1, false, &mut Azar::nuevo(semilla)),
                ));
                casos.push((
                    "uno-mas-visible",
                    Escenario::caidos_de_mas(n, 1, true, &mut Azar::nuevo(semilla)),
                ));
                casos.push((
                    "en-el-medio",
                    Escenario::cae_uno_en_el_medio(n, &mut Azar::nuevo(semilla)),
                ));
            }
            if n >= 7 {
                casos.push((
                    "maximo",
                    Escenario::caidos_de_mas(n, (n - 1) / 2 - 1, false, &mut Azar::nuevo(semilla)),
                ));
            }
            for (clave, escenario) in casos {
                let resultado = Simulador::<A>::nuevo(&escenario, semilla).correr();
                assert!(
                    resultado.correcto(),
                    "{} {clave} n={n} semilla={semilla}: {resultado:?}",
                    A::NOMBRE
                );
                // ningún mensaje queda circulando sin fin
                assert!(
                    resultado.mensajes < 200 * (n * n) as u64,
                    "{} {clave} n={n} semilla={semilla}: {} mensajes",
                    A::NOMBRE,
                    resultado.mensajes
                );
            }
        }
    }
}

#[test]
fn bully_siempre_termina_con_un_coordinador_que_tiene_todo_lo_confirmado() {
    verificar::<NodoBully>(300);
}

#[test]
fn anillo_siempre_termina_con_un_coordinador_que_tiene_todo_lo_confirmado() {
    verificar::<NodoAnillo>(300);
}

/// Tres nodos al día, cae el 3 y el 1 lo nota primero.
fn tres_nodos() -> Escenario {
    Escenario {
        n: 3,
        lider_caido: 3,
        epoca: 3,
        logs: vec![(3, 100); 3],
        deteccion: vec![Some(0), Some(200_000), None],
        muertes: Vec::new(),
        falla_visible: false,
        confirmado: (3, 100),
    }
}

#[test]
fn bully_a_igual_log_gana_el_de_mayor_id() {
    let resultado = Simulador::<NodoBully>::nuevo(&tres_nodos(), 1).correr();
    assert_eq!(resultado.lider.map(|(lider, _)| lider), Some(2));
    assert!(resultado.correcto());
}

#[test]
fn anillo_a_igual_log_gana_el_de_mayor_id_con_dos_vueltas() {
    let resultado = Simulador::<NodoAnillo>::nuevo(&tres_nodos(), 1).correr();
    assert_eq!(resultado.lider.map(|(lider, _)| lider), Some(2));
    // dos nodos vivos: dos saltos de ELECTION y dos de COORDINATOR
    assert_eq!(resultado.mensajes, 4);
    assert!(resultado.correcto());
}

/// Tres nodos, cae el 3; el 1 tiene el log más completo y el 2, de mayor id, uno más corto.
fn log_contra_id() -> Escenario {
    let mut escenario = tres_nodos();
    escenario.logs = vec![(3, 101), (3, 100), (3, 100)];
    escenario
}

#[test]
fn bully_gana_el_de_log_mas_completo_aunque_tenga_menor_id() {
    let resultado = Simulador::<NodoBully>::nuevo(&log_contra_id(), 1).correr();
    assert_eq!(resultado.lider.map(|(lider, _)| lider), Some(1));
}

#[test]
fn anillo_gana_el_de_log_mas_completo_aunque_tenga_menor_id() {
    let resultado = Simulador::<NodoAnillo>::nuevo(&log_contra_id(), 1).correr();
    assert_eq!(resultado.lider.map(|(lider, _)| lider), Some(1));
}

/// Cinco nodos, cae el 5 y además están caídos el 3 y el 4: quedan dos vivos, que no son
/// mayoría.
fn sin_mayoria() -> Escenario {
    Escenario {
        n: 5,
        lider_caido: 5,
        epoca: 5,
        logs: vec![(5, 100); 5],
        deteccion: vec![Some(0), Some(1_000), None, None, None],
        muertes: vec![(3, 0), (4, 0)],
        falla_visible: true,
        confirmado: (5, 100),
    }
}

#[test]
fn bully_sin_mayoria_nadie_asume() {
    let resultado = Simulador::<NodoBully>::nuevo(&sin_mayoria(), 1).correr();
    assert_eq!(resultado.lider, None);
}

#[test]
fn anillo_sin_mayoria_nadie_asume() {
    let resultado = Simulador::<NodoAnillo>::nuevo(&sin_mayoria(), 1).correr();
    assert_eq!(resultado.lider, None);
}
