//! Corre los escenarios con los dos algoritmos y escribe las tablas de la comparación.
//!
//! Sin argumentos corre todo y escribe `resultados/resumen.md` y `resultados/resumen.csv`, en la
//! carpeta del prototipo aunque se lo llame desde otra.
//! Con `traza <bully|anillo> <escenario> <n> <semilla>` imprime una sola corrida paso a paso.

use prototipo_eleccion::algoritmo::Algoritmo;
use prototipo_eleccion::azar::Azar;
use prototipo_eleccion::escenario::Escenario;
use prototipo_eleccion::nodo_anillo::NodoAnillo;
use prototipo_eleccion::nodo_bully::NodoBully;
use prototipo_eleccion::resultado::Resultado;
use prototipo_eleccion::simulador::Simulador;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::Instant;

/// Corridas por cada combinación de escenario, cantidad de nodos y algoritmo.
const CORRIDAS: u64 = 1_000;

/// Cantidades de nodos que se prueban.
const TAMANIOS: [usize; 6] = [3, 5, 7, 9, 15, 31];

/// Escenarios: clave para la línea de comandos, descripción y cantidad mínima de nodos.
const ESCENARIOS: [(&str, &str, usize); 7] = [
    (
        "escalonada",
        "Cae el coordinador; los demás lo notan en momentos distintos",
        3,
    ),
    (
        "simultanea",
        "Cae el coordinador; todos lo notan a la vez",
        3,
    ),
    (
        "atrasado",
        "Inicia la elección el nodo de log más atrasado",
        3,
    ),
    ("uno-mas", "Además hay otro nodo caído, sin aviso", 5),
    (
        "uno-mas-visible",
        "Además hay otro nodo caído, con conexión rechazada",
        5,
    ),
    (
        "maximo",
        "Están caídos todos los nodos que se toleran, sin aviso",
        7,
    ),
    ("en-el-medio", "Se cae otro nodo en medio de la elección", 5),
];

/// Arma el escenario `clave` para `n` nodos con el azar de la corrida.
fn armar(clave: &str, n: usize, azar: &mut Azar) -> Option<Escenario> {
    Some(match clave {
        "escalonada" => Escenario::deteccion_escalonada(n, azar),
        "simultanea" => Escenario::deteccion_simultanea(n, azar),
        "atrasado" => Escenario::arranca_el_mas_atrasado(n, azar),
        "uno-mas" => Escenario::caidos_de_mas(n, 1, false, azar),
        "uno-mas-visible" => Escenario::caidos_de_mas(n, 1, true, azar),
        "maximo" => Escenario::caidos_de_mas(n, (n - 1) / 2 - 1, false, azar),
        "en-el-medio" => Escenario::cae_uno_en_el_medio(n, azar),
        _ => return None,
    })
}

/// Valor en la posición `por_mil` (de 0 a 1000) de una lista ordenada.
fn percentil(ordenados: &[u64], por_mil: usize) -> u64 {
    if ordenados.is_empty() {
        return 0;
    }
    ordenados[(ordenados.len() * por_mil / 1000).min(ordenados.len() - 1)]
}

/// Mediana, percentil 99 y máximo de una medición.
fn resumen(mut valores: Vec<u64>) -> (u64, u64, u64) {
    valores.sort_unstable();
    (
        percentil(&valores, 500),
        percentil(&valores, 990),
        valores.last().copied().unwrap_or(0),
    )
}

/// Microsegundos a milisegundos con un decimal.
fn ms(micros: u64) -> String {
    format!("{:.1}", micros as f64 / 1_000.0)
}

/// Corre `CORRIDAS` veces un escenario con un algoritmo y agrega una fila a cada tabla.
/// Devuelve cuántas corridas no terminaron bien.
fn medir<A: Algoritmo>(
    clave: &str,
    n: usize,
    tabla: &mut String,
    csv: &mut String,
) -> Result<u64, std::fmt::Error> {
    let inicio = Instant::now();
    let mut resultados: Vec<Resultado> = Vec::new();
    for semilla in 0..CORRIDAS {
        let mut azar = Azar::nuevo(semilla);
        let Some(escenario) = armar(clave, n, &mut azar) else {
            continue;
        };
        resultados.push(Simulador::<A>::nuevo(&escenario, semilla).correr());
    }
    let cpu = inicio.elapsed().as_micros() as u64 / CORRIDAS.max(1);
    let incorrectas = resultados.iter().filter(|r| !r.correcto()).count() as u64;
    let mensajes = resumen(resultados.iter().map(|r| r.mensajes).collect());
    let bytes = resumen(resultados.iter().map(|r| r.bytes).collect());
    let grande = resumen(resultados.iter().map(|r| r.mensaje_mas_grande).collect());
    let lider = resumen(resultados.iter().filter_map(|r| r.t_lider).collect());
    let todos = resumen(resultados.iter().filter_map(|r| r.t_todos).collect());
    let elecciones = resumen(resultados.iter().map(|r| r.elecciones).collect());
    writeln!(
        tabla,
        "| {n} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
        A::NOMBRE,
        mensajes.0,
        mensajes.1,
        mensajes.2,
        bytes.0,
        grande.2,
        ms(lider.0),
        ms(lider.1),
        ms(todos.0),
        ms(todos.1),
        elecciones.0,
        incorrectas,
    )?;
    writeln!(
        csv,
        "{clave},{n},{},{},{},{},{},{},{},{},{},{},{},{},{},{cpu},{incorrectas}",
        A::NOMBRE,
        mensajes.0,
        mensajes.1,
        mensajes.2,
        bytes.0,
        bytes.1,
        grande.2,
        lider.0,
        lider.1,
        lider.2,
        todos.0,
        todos.1,
        elecciones.0,
    )?;
    Ok(incorrectas)
}

/// Corre todos los escenarios y escribe las tablas.
fn comparar() -> Result<(), String> {
    let mut tabla = String::new();
    let mut csv = String::from(
        "escenario,n,algoritmo,mensajes_mediana,mensajes_p99,mensajes_max,bytes_mediana,bytes_p99,\
         mensaje_mas_grande,lider_us_mediana,lider_us_p99,lider_us_max,todos_us_mediana,\
         todos_us_p99,elecciones_mediana,cpu_us_por_corrida,incorrectas\n",
    );
    let mut incorrectas = 0;
    for (clave, descripcion, minimo) in ESCENARIOS {
        let encabezado = format!(
            "\n### {descripcion}\n\n| N | Algoritmo | Mensajes (mediana) | Mensajes (p99) | Mensajes (máx) | Bytes (mediana) | Mensaje más grande (bytes) | Hasta tener coordinador, ms (mediana) | ídem (p99) | Hasta que todos lo conocen, ms (mediana) | ídem (p99) | Elecciones iniciadas (mediana) | Corridas incorrectas |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n"
        );
        tabla.push_str(&encabezado);
        for n in TAMANIOS.into_iter().filter(|n| *n >= minimo) {
            incorrectas +=
                medir::<NodoBully>(clave, n, &mut tabla, &mut csv).map_err(|e| e.to_string())?;
            incorrectas +=
                medir::<NodoAnillo>(clave, n, &mut tabla, &mut csv).map_err(|e| e.to_string())?;
        }
    }
    let carpeta = Path::new(env!("CARGO_MANIFEST_DIR")).join("resultados");
    fs::create_dir_all(&carpeta).map_err(|e| e.to_string())?;
    fs::write(carpeta.join("resumen.md"), &tabla).map_err(|e| e.to_string())?;
    fs::write(carpeta.join("resumen.csv"), &csv).map_err(|e| e.to_string())?;
    println!("{tabla}");
    println!("corridas incorrectas en total: {incorrectas}");
    Ok(())
}

/// Imprime una corrida paso a paso.
fn traza(args: &[String]) -> Result<(), String> {
    let [algoritmo, clave, n, semilla] = args else {
        return Err("uso: traza <bully|anillo> <escenario> <n> <semilla>".to_string());
    };
    let n: usize = n.parse().map_err(|_| format!("n inválido: {n}"))?;
    let semilla: u64 = semilla
        .parse()
        .map_err(|_| format!("semilla inválida: {semilla}"))?;
    let mut azar = Azar::nuevo(semilla);
    let escenario =
        armar(clave, n, &mut azar).ok_or_else(|| format!("escenario desconocido: {clave}"))?;
    println!(
        "coordinador caído: {}; logs (época, seq) por nodo: {:?}; otros caídos: {:?}",
        escenario.lider_caido, escenario.logs, escenario.muertes
    );
    let resultado = match algoritmo.as_str() {
        "bully" => Simulador::<NodoBully>::nuevo(&escenario, semilla)
            .con_traza()
            .correr(),
        "anillo" => Simulador::<NodoAnillo>::nuevo(&escenario, semilla)
            .con_traza()
            .correr(),
        _ => return Err(format!("algoritmo desconocido: {algoritmo}")),
    };
    println!(
        "coordinador final: {:?}; mensajes: {} {:?}; bytes: {}; correcto: {}",
        resultado.lider,
        resultado.mensajes,
        resultado.por_tipo,
        resultado.bytes,
        resultado.correcto()
    );
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let salida = match args.first().map(String::as_str) {
        Some("traza") => traza(&args[1..]),
        None => comparar(),
        Some(otro) => Err(format!("opción desconocida: {otro}")),
    };
    if let Err(error) = salida {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
