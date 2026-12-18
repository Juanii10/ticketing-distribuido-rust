"""Escenarios de concurrencia, fallas y carga contra los binarios reales del cluster.

Levanta tres nodos y los dos mocks como procesos, corre el escenario pedido y al final verifica,
leyendo los logs en disco de los nodos y los de los mocks, que los tres nodos tienen el mismo log,
que ningún asiento tiene dos dueños, que todo cobro tiene su venta anotada y terminó en entrada, y
que ninguna entrada salió sin cobro.

Uso: python3 escenarios.py <carpeta con nodo, mock_pagos y mock_mail> <eventos.txt> <escenario>...
Escenarios: contencion, caos, validar, vencimiento, cancelar, reinicio, lenta, ack, congelado,
despierta, carga. Usa los puertos 27001 a 27901 de 127.0.0.1.
"""
import itertools, os, platform, random, re, signal, socket, subprocess, sys, tempfile, threading, time, traceback
from collections import defaultdict

BIN, EVENTOS = sys.argv[1], sys.argv[2]
BASE = 27000
NODOS = {i: (f"127.0.0.1:{BASE+i}", f"127.0.0.1:{BASE+100+i}") for i in (1, 2, 3)}
PAGOS, MAIL = BASE + 900, BASE + 901
IDS = itertools.count(1)


def nuevo_id():
    """Id para un pedido nuevo. Quien reintenta repite la línea entera, así que repite el id."""
    return f"ped-{next(IDS)}"


class Cluster:
    def __init__(self, nombre, reserva_ms=60000, pagos_args=(), mail_args=(), latido=300):
        self.dir = tempfile.mkdtemp(prefix=f"esc-{nombre}-")
        self.reserva_ms, self.latido = reserva_ms, latido
        with open(f"{self.dir}/nodos.txt", "w") as f:
            for i, (n, c) in NODOS.items():
                f.write(f"{i} {n} {c}\n")
        self.procs = {}
        self.arrancar_mock("pagos", PAGOS, pagos_args)
        self.arrancar_mock("mail", MAIL, mail_args)
        for i in NODOS:
            self.arrancar(i)

    def arrancar_mock(self, cual, puerto, args):
        if cual in self.procs:
            self.procs[cual].kill(); self.procs[cual].wait()
        out = open(f"{self.dir}/{cual}.out", "a")
        self.procs[cual] = subprocess.Popen([f"{BIN}/mock_{cual}", "--puerto", str(puerto), "--log", f"{self.dir}/{cual}.log", *map(str, args)],
                                            stdout=out, stderr=out)
        time.sleep(0.2)

    def arrancar(self, i):
        out = open(f"{self.dir}/nodo-{i}.out", "a")
        self.procs[i] = subprocess.Popen([f"{BIN}/nodo", "--id", str(i), "--config", f"{self.dir}/nodos.txt", "--eventos", EVENTOS,
                                          "--log", f"{self.dir}/nodo-{i}.log", "--pagos", f"127.0.0.1:{PAGOS}", "--mail", f"127.0.0.1:{MAIL}",
                                          "--reserva-ms", str(self.reserva_ms), "--latido-ms", str(self.latido)], stdout=out, stderr=out)

    def matar(self, i):
        self.procs[i].kill(); self.procs[i].wait()

    def pausar(self, i):
        self.procs[i].send_signal(signal.SIGSTOP)

    def seguir(self, i):
        self.procs[i].send_signal(signal.SIGCONT)

    def cerrar(self):
        for p in self.procs.values():
            try:
                p.send_signal(signal.SIGCONT); p.kill(); p.wait()
            except Exception:
                pass


def pedir_una(puerto, linea, timeout=5):
    with socket.create_connection(("127.0.0.1", puerto), timeout=timeout) as s:
        s.sendall((linea + "\n").encode())
        return s.makefile().readline().strip()


def lider():
    for i, (_, c) in NODOS.items():
        try:
            if pedir_una(int(c.split(":")[1]), "PING", 1) == "OK":
                return i
        except Exception:
            pass
    return None


def esperar_lider(t=15):
    fin = time.time() + t
    while time.time() < fin:
        l = lider()
        if l:
            return l
        time.sleep(0.1)
    raise RuntimeError("sin líder")


class Cliente:
    """Conexión persistente que sigue al líder y reintenta el mismo comando."""

    def __init__(self):
        self.s, self.f = None, None

    def _conectar(self):
        while True:
            l = lider()
            if l:
                try:
                    self.s = socket.create_connection(("127.0.0.1", BASE + 100 + l), timeout=10)
                    self.f = self.s.makefile()
                    return
                except Exception:
                    pass
            time.sleep(0.1)

    def pedir(self, linea, reintentos=40):
        for _ in range(reintentos):
            try:
                if not self.s:
                    self._conectar()
                self.s.sendall((linea + "\n").encode())
                r = self.f.readline().strip()
                if not r:
                    raise ConnectionError
                if r.startswith("ERR NO_LIDER") or r == "ERR SIN_QUORUM":
                    self.cerrar(); time.sleep(0.15); continue
                return r
            except Exception:
                self.cerrar(); time.sleep(0.15)
        return "SIN_RESPUESTA"

    def cerrar(self):
        try:
            self.s and self.s.close()
        except Exception:
            pass
        self.s, self.f = None, None


def time_wait_hacia(*puertos):
    """Sockets en TIME_WAIT cuyo destino es alguno de los puertos, en Linux (ss) o en macOS (netstat)."""
    if platform.system() == "Linux":
        salida = subprocess.run(["ss", "-tan", "state", "time-wait"], capture_output=True, text=True).stdout
        return sum(1 for l in salida.splitlines() if any(l.split()[-1:] == [f"127.0.0.1:{p}"] for p in puertos))
    salida = subprocess.run(["netstat", "-an", "-p", "tcp"], capture_output=True, text=True).stdout
    return sum(1 for l in salida.splitlines() if "TIME_WAIT" in l and any(f".{p} " in l for p in puertos))


# ---------- lectura de logs y verificación ----------

def leer_log(ruta):
    """Las entradas confirmadas del log en disco de un nodo, como (seq, operación).

    El archivo tiene entradas anotadas, registros COMMIT y registros EPOCA. Una entrada con una
    secuencia que ya estaba reemplaza a esa y a las siguientes, y vale hasta el último COMMIT.
    """
    if not os.path.exists(ruta):
        return []
    out, confirmado = [], 0
    for l in open(ruta):
        p = l.split(" ", 2)
        if p[0] == "COMMIT":
            confirmado = int(p[1])
        elif len(p) == 3 and p[0].isdigit():
            seq = int(p[0])
            del out[seq - 1:]
            out.append((seq, p[2].strip()))
    return out[:confirmado]


def estado_desde_log(log):
    res = {}
    for seq, op in log:
        p = op.split()
        if p[0] == "RESERVAR":
            res[int(p[3])] = {"ev": int(p[2]), "asientos": p[5:], "estado": "RESERVADA", "op": None, "falta_terminar": False}
        elif p[0] == "PREPARAR":
            res[int(p[1])].update(estado="PREPARANDO", op=p[2])
        elif p[0] == "CONFIRMAR":
            res[int(p[1])].update(estado="CONFIRMADA", falta_terminar=True)
        elif p[0] == "ABORTAR":
            res[int(p[1])].update(estado="CANCELADA RECHAZADO", falta_terminar=True)
        elif p[0] == "TERMINAR":
            v = res[int(p[1])]
            v["falta_terminar"] = False
            if v["estado"] == "CONFIRMADA":
                v["estado"] = "TERMINADA"
        elif p[0] == "LIBERAR":
            res[int(p[1])]["estado"] = "CANCELADA " + p[2]
    return res


def log_mock(dirr, cual):
    """Lo que anotó un mock en su log en disco: op -> (pasos, datos del PREPARE).

    Los pasos son READY o RECHAZADO, que es lo que contestó al PREPARE, y después COMMIT o ABORT.
    """
    out = {}
    if os.path.exists(f"{dirr}/{cual}.log"):
        for l in open(f"{dirr}/{cual}.log"):
            p = l.split(" ", 2)
            if len(p) < 2 or not l.endswith("\n"):
                continue
            pasos, datos = out.get(p[1].strip(), ([], ""))
            out[p[1].strip()] = (pasos + [p[0]], p[2].strip() if len(p) == 3 else datos)
    return out


def cobros_mock(dirr):
    """Las operaciones que pagos cobró (recibieron el COMMIT) y las que rechazó en el PREPARE."""
    log = log_mock(dirr, "pagos")
    return {op for op, (pasos, _) in log.items() if "COMMIT" in pasos}, {op for op, (pasos, _) in log.items() if "RECHAZADO" in pasos}


def mails_mock(dirr):
    """Las entradas que mail envió: las de las operaciones que recibieron el COMMIT."""
    out = set()
    for pasos, datos in log_mock(dirr, "mail").values():
        if "COMMIT" in pasos:
            out.update(datos.split()[1:])
    return out


def esperar_terminales(c, t=40):
    fin = time.time() + t
    while time.time() < fin:
        l = lider()
        if l:
            est = estado_desde_log(leer_log(f"{c.dir}/nodo-{l}.log"))
            pend = [r for r, v in est.items() if v["estado"] == "PREPARANDO" or v["falta_terminar"]]
            if not pend:
                return []
        time.sleep(0.5)
    return pend


def verificar(c, nombre, esperar=True, permitir_pendientes=False):
    problemas = []
    pend = esperar_terminales(c) if esperar else []
    if pend and not permitir_pendientes:
        problemas.append(f"compras que no terminaron: {pend[:10]}")
    time.sleep(2 * c.latido / 1000 * 4)  # dar tiempo a que las réplicas se pongan al día
    logs = {i: leer_log(f"{c.dir}/nodo-{i}.log") for i in NODOS}
    largos = {i: len(l) for i, l in logs.items()}
    # 1. los logs coinciden en el prefijo común y no tienen huecos
    for i, l in logs.items():
        if [s for s, _ in l] != list(range(1, len(l) + 1)):
            problemas.append(f"nodo {i}: secuencias con huecos o repetidas")
    ids = list(NODOS)
    for a in ids:
        for b in ids:
            if a < b:
                n = min(largos[a], largos[b])
                dif = [k for k in range(n) if logs[a][k][1] != logs[b][k][1]]
                if dif:
                    k = dif[0]
                    problemas.append(f"logs {a} y {b} divergen en seq {k+1}: '{logs[a][k][1]}' vs '{logs[b][k][1]}'")
    ref = max(ids, key=lambda i: largos[i])
    est = estado_desde_log(logs[ref])
    # 2. ningún asiento en dos reservas vivas o vendidas
    dueños = defaultdict(list)
    for r, v in est.items():
        if not v["estado"].startswith("CANCELADA"):
            for a in v["asientos"]:
                dueños[(v["ev"], a)].append(r)
    dobles = {k: v for k, v in dueños.items() if len(v) > 1}
    if dobles:
        problemas.append(f"asientos con dos dueños: {list(dobles.items())[:5]}")
    # 3. cobros <-> entradas
    cobradas, rechazadas = cobros_mock(c.dir)
    op_res = {v["op"]: (r, v) for r, v in est.items() if v["op"]}
    for op in cobradas:
        if op not in op_res:
            problemas.append(f"cobro {op} sin PREPARAR en el log")
        elif op_res[op][1]["estado"] not in ("CONFIRMADA", "TERMINADA"):
            problemas.append(f"pagos cobró {op} pero la reserva {op_res[op][0]} quedó {op_res[op][1]['estado']}")
    for op in rechazadas:
        if op not in op_res:
            problemas.append(f"rechazo {op} sin PREPARAR en el log")
        elif op_res[op][1]["estado"] != "CANCELADA RECHAZADO" and not (permitir_pendientes and op_res[op][1]["estado"] == "PREPARANDO"):
            problemas.append(f"pagos rechazó {op} pero la reserva {op_res[op][0]} quedó {op_res[op][1]['estado']}")
    mails = mails_mock(c.dir)
    for r, v in est.items():
        if v["estado"] == "TERMINADA":
            if v["op"] not in cobradas:
                problemas.append(f"reserva {r} terminada sin cobro")
            faltan = [a for a in v["asientos"] if f"{r}-{a}" not in mails]
            if faltan:
                problemas.append(f"reserva {r} terminada sin mail de {faltan}")
    for e in mails:
        r = int(e.split("-")[0])
        if est.get(r, {}).get("estado") not in ("CONFIRMADA", "TERMINADA"):
            problemas.append(f"mail de {e} para una reserva en {est.get(r, {}).get('estado')}")
        elif est[r]["op"] not in cobradas:
            problemas.append(f"mail de {e} sin que pagos cobrara")
    estados = defaultdict(int)
    for v in est.values():
        estados[v["estado"]] += 1
    print(f"[{nombre}] logs {largos}; reservas por estado {dict(estados)}; cobros {len(cobradas)}; rechazos {len(rechazadas)}; mails {len(mails)}")
    for p in problemas:
        print(f"[{nombre}] PROBLEMA: {p}")
    if not problemas:
        print(f"[{nombre}] invariantes OK")
    return problemas, est


# ---------- escenarios ----------

def contencion():
    c = Cluster("contencion")
    try:
        esperar_lider()
        obtenidos, rechazos = [], [0]
        lock = threading.Lock()

        def cliente():
            cl = Cliente()
            while True:
                r = cl.pedir(f"RESERVAR {nuevo_id()} 2 3")
                if r.startswith("OK RESERVA"):
                    with lock:
                        obtenidos.append(r.split()[5:])
                else:
                    with lock:
                        rechazos[0] += 1
                    break
            cl.cerrar()
        hs = [threading.Thread(target=cliente) for _ in range(40)]
        t0 = time.time()
        [h.start() for h in hs]; [h.join() for h in hs]
        asientos = [a for o in obtenidos for a in o]
        print(f"[contencion] {len(obtenidos)} reservas de 3 en {time.time()-t0:.1f}s, {len(asientos)} asientos, {len(set(asientos))} distintos, libres al final: {pedir_una(BASE+100+lider(), 'ASIENTOS 2').split()[2]}")
        p, _ = verificar(c, "contencion", esperar=False)
        if len(asientos) != len(set(asientos)):
            p.append("asientos repetidos entre respuestas")
        return p
    finally:
        c.cerrar()


def compras_con_caos():
    c = Cluster("caos", pagos_args=("--caida", 30, "--rechazo", 20, "--latencia-ms", 20), mail_args=("--caida", 30))
    try:
        l = esperar_lider()
        stop = time.time() + 9
        resultados = defaultdict(int)
        lock = threading.Lock()

        def cliente(k):
            cl = Cliente()
            n = 0
            while time.time() < stop:
                n += 1
                r = cl.pedir(f"RESERVAR {nuevo_id()} 1 {random.randint(1,3)}")
                if not r.startswith("OK RESERVA"):
                    with lock: resultados["reservar " + r[:25]] += 1
                    continue
                rid = r.split()[2]
                op = f"op-{k}-{n}"
                time.sleep(random.uniform(0, 0.05))
                r = cl.pedir(f"COMPRAR {rid} {op} c{k}@mail 1000")
                with lock:
                    resultados[" ".join(r.split()[:2] + r.split()[4:5])] += 1
            cl.cerrar()
        hs = [threading.Thread(target=cliente, args=(k,)) for k in range(24)]
        [h.start() for h in hs]
        time.sleep(1.5)
        replica = [i for i in NODOS if i != l][0]
        print(f"[caos] pauso la réplica {replica} 2 s"); c.pausar(replica); time.sleep(2); c.seguir(replica)
        time.sleep(1)
        print(f"[caos] mato al líder {l}"); c.matar(l)
        time.sleep(3)
        print(f"[caos] vuelve el {l}"); c.arrancar(l)
        [h.join() for h in hs]
        print(f"[caos] respuestas a COMPRAR: {dict(resultados)}")
        p, _ = verificar(c, "caos")
        return p
    finally:
        c.cerrar()


def validacion_concurrente():
    c = Cluster("validar")
    try:
        esperar_lider()
        cl = Cliente()
        r = cl.pedir(f"RESERVAR {nuevo_id()} 1 2"); rid = r.split()[2]; asiento = r.split()[5]
        r = cl.pedir(f"COMPRAR {rid} op-v v@mail 100")
        assert "CONFIRMADA" in r, r
        entrada = f"{rid}-{asiento}"
        res = []
        lock = threading.Lock()
        barrera = threading.Barrier(30)

        def molinete():
            m = Cliente(); m._conectar(); barrera.wait()
            x = m.pedir(f"VALIDAR {nuevo_id()} {entrada}")
            with lock: res.append(x)
            m.cerrar()
        hs = [threading.Thread(target=molinete) for _ in range(30)]
        [h.start() for h in hs]; [h.join() for h in hs]
        cuenta = defaultdict(int)
        for x in res: cuenta[x] += 1
        print(f"[validar] 30 molinetes con {entrada}: {dict(cuenta)}")
        p, _ = verificar(c, "validar", esperar=False)
        if cuenta.get("OK", 0) != 1:
            p.append(f"la entrada se aceptó {cuenta.get('OK',0)} veces")
        return p
    finally:
        c.cerrar()


def vencimiento_vs_comprar():
    c = Cluster("vencimiento", reserva_ms=300)
    try:
        esperar_lider()
        res = defaultdict(int); lock = threading.Lock()

        def cliente(k):
            cl = Cliente()
            for n in range(15):
                r = cl.pedir(f"RESERVAR {nuevo_id()} 1 1")
                if not r.startswith("OK RESERVA"):
                    continue
                time.sleep(random.uniform(0.25, 0.35) + random.choice([0, 0, 2.0]))
                r = cl.pedir(f"COMPRAR {r.split()[2]} op-{k}-{n} x@mail 100")
                with lock: res[" ".join(r.split()[:2] + r.split()[4:5])] += 1
            cl.cerrar()
        hs = [threading.Thread(target=cliente, args=(k,)) for k in range(12)]
        [h.start() for h in hs]; [h.join() for h in hs]
        time.sleep(3)
        print(f"[vencimiento] {dict(res)}")
        p, est = verificar(c, "vencimiento")
        quedan = [r for r, v in est.items() if v["estado"] == "RESERVADA"]
        if quedan:
            p.append(f"reservas vencidas que nadie liberó: {quedan[:10]}")
        return p
    finally:
        c.cerrar()


def cancelar_vs_comprar():
    c = Cluster("cancelar", pagos_args=("--latencia-ms", 50))
    try:
        esperar_lider()
        res = defaultdict(int); lock = threading.Lock()
        for n in range(40):
            cl = Cliente(); r = cl.pedir(f"RESERVAR {nuevo_id()} 1 1"); rid = r.split()[2]; cl.cerrar()
            b = threading.Barrier(2)

            def comprar():
                x = Cliente(); x._conectar(); b.wait(); time.sleep(random.uniform(0, 0.06))
                y = x.pedir(f"COMPRAR {rid} op-c{n} z@mail 100"); x.cerrar()
                with lock: res["comprar " + " ".join(y.split()[:2] + y.split()[4:5])] += 1

            def cancelar():
                x = Cliente(); x._conectar(); b.wait(); time.sleep(random.uniform(0, 0.06))
                y = x.pedir(f"CANCELAR {rid}"); x.cerrar()
                with lock: res["cancelar " + " ".join(y.split()[:2] + y.split()[4:5])] += 1
            hs = [threading.Thread(target=comprar), threading.Thread(target=cancelar)]
            [h.start() for h in hs]; [h.join() for h in hs]
        print(f"[cancelar] {dict(res)}")
        p, _ = verificar(c, "cancelar")
        return p
    finally:
        c.cerrar()


def reinicio_total():
    """Se caen los tres nodos y pagos con compras a medias; cuando vuelven, cada compra sigue desde lo que dice el log."""
    c = Cluster("reinicio", pagos_args=("--latencia-ms", 500))
    try:
        l = esperar_lider()
        cl = Cliente()
        reservas = [cl.pedir(f"RESERVAR {nuevo_id()} 1 2").split()[2] for _ in range(10)]
        cl.cerrar()

        def comprar(n):
            try:
                pedir_una(BASE + 100 + l, f"COMPRAR {reservas[n]} op-r{n} r@mail 100")
            except Exception:
                pass
        # las primeras cinco llegan a tener su respuesta: quedan decididas y con la fase 2 por la mitad
        hs = [threading.Thread(target=comprar, args=(n,)) for n in range(10)]
        [h.start() for h in hs[:5]]; time.sleep(0.4)
        # las otras cinco quedan esperando el READY de pagos
        [h.start() for h in hs[5:]]; time.sleep(0.4)
        for i in NODOS: c.matar(i)
        est = estado_desde_log(leer_log(f"{c.dir}/nodo-{l}.log"))
        a_medias = defaultdict(int)
        for v in est.values():
            if v["estado"] == "PREPARANDO" or v["falta_terminar"]:
                a_medias[v["estado"]] += 1
        print(f"[reinicio] antes de matar a todos, compras a medias: {dict(a_medias)}")
        [h.join() for h in hs]
        c.arrancar_mock("pagos", PAGOS, ())
        time.sleep(0.5)
        for i in NODOS: c.arrancar(i)
        esperar_lider()
        p, est = verificar(c, "reinicio")
        if not a_medias:
            p.append("el escenario no dejó ninguna compra a medias")
        sin_vender = [r for r in reservas if est.get(int(r), {}).get("estado") != "TERMINADA"]
        if sin_vender:
            p.append(f"compras que no terminaron vendidas: {sin_vender}")
        return p
    finally:
        c.cerrar()


def replica_lenta():
    c = Cluster("lenta")
    try:
        l = esperar_lider()
        replica = [i for i in NODOS if i != l][0]
        c.pausar(replica)
        cl = Cliente(); t = []
        for _ in range(20):
            t0 = time.time(); cl.pedir(f"RESERVAR {nuevo_id()} 1 1"); t.append((time.time() - t0) * 1000)
        nuevo = lider()
        c.seguir(replica); cl.cerrar()
        t.sort()
        print(f"[lenta] réplica {replica} pausada: mediana {t[10]:.0f} ms, máx {t[-1]:.0f} ms; líder antes {l}, después {nuevo}")
        p, _ = verificar(c, "lenta", esperar=False)
        if nuevo != l:
            p.append("cambió el líder por una réplica lenta")
        if t[10] > 200:
            p.append("las escrituras se frenan con una réplica lenta")
        return p
    finally:
        c.cerrar()


ESC = dict(contencion=contencion, caos=compras_con_caos, validar=validacion_concurrente, vencimiento=vencimiento_vs_comprar,
           cancelar=cancelar_vs_comprar, reinicio=reinicio_total, lenta=replica_lenta)


def ack_perdido():
    """Réplica 3 caída; la 2 se congela justo cuando le llega un REPLICAR y se despierta después del timeout."""
    c = Cluster("ack")
    try:
        l = esperar_lider()
        otras = [i for i in NODOS if i != l]
        r2, r3 = otras
        cl = Cliente(); cl.pedir(f"RESERVAR {nuevo_id()} 1 1")
        c.matar(r3); time.sleep(1.5)  # el líder da por caída a la 3
        c.pausar(r2)
        # escritura que la 2 recibe en el buffer pero no contesta a tiempo
        r = pedir_una(BASE + 100 + l, f"RESERVAR {nuevo_id()} 1 2", timeout=10)
        print(f"[ack] con la 2 congelada: {r}")
        c.seguir(r2); time.sleep(0.3)
        print(f"[ack] logs tras despertar la 2: lider {len(leer_log(f'{c.dir}/nodo-{l}.log'))}, 2: {len(leer_log(f'{c.dir}/nodo-{r2}.log'))}")
        r = pedir_una(BASE + 100 + l, f"RESERVAR {nuevo_id()} 1 3", timeout=10)
        print(f"[ack] siguiente escritura con la 2 despierta: {r}")
        c.arrancar(r3); time.sleep(3)
        r = pedir_una(BASE + 100 + lider(), f"RESERVAR {nuevo_id()} 1 4", timeout=10)
        print(f"[ack] con la 3 de vuelta: {r}")
        p, _ = verificar(c, "ack", esperar=False)
        return p
    finally:
        c.cerrar()


ESC["ack"] = ack_perdido


def lider_congelado():
    """El líder se congela 3 s con clientes comprando; al despertar tiene que bajarse sin escribir nada."""
    c = Cluster("congelado")
    try:
        l = esperar_lider()
        stop = time.time() + 7; res = defaultdict(int); lock = threading.Lock()

        def cliente(k):
            cl = Cliente(); n = 0
            while time.time() < stop:
                n += 1; time.sleep(0.03); r = cl.pedir(f"RESERVAR {nuevo_id()} 1 1")
                if r.startswith("OK RESERVA"):
                    r = cl.pedir(f"COMPRAR {r.split()[2]} op-{k}-{n} a@mail 10")
                with lock: res[" ".join(r.split()[:2] + r.split()[4:5])] += 1
            cl.cerrar()
        hs = [threading.Thread(target=cliente, args=(k,)) for k in range(8)]
        [h.start() for h in hs]; time.sleep(1.5)
        c.pausar(l); time.sleep(3); nuevo = lider(); c.seguir(l)
        time.sleep(1.5); lideres = [i for i, (_, cc) in NODOS.items() if pedir_una(int(cc.split(":")[1]), "PING", 2) == "OK"]
        [h.join() for h in hs]
        print(f"[congelado] líder {l} congelado; mientras tanto asumió {nuevo}; después de despertar responden como líder: {lideres}; {dict(res)}")
        p, _ = verificar(c, "congelado")
        if len(lideres) != 1:
            p.append(f"líderes después de despertar: {lideres}")
        return p
    finally:
        c.cerrar()


ESC["congelado"] = lider_congelado


def replica_despierta():
    """Una réplica se congela mientras el líder sigue escribiendo y despierta atrasada."""
    c = Cluster("despierta", latido=int(os.environ.get("LATIDO", "300")))
    try:
        l = esperar_lider()
        r = [i for i in NODOS if i != l][0]
        cl = Cliente()
        c.pausar(r)
        for _ in range(20):
            cl.pedir(f"RESERVAR {nuevo_id()} 1 1")
        largos_antes = {i: len(leer_log(f"{c.dir}/nodo-{i}.log")) for i in NODOS}
        time.sleep(2); c.seguir(r); time.sleep(1.5)
        nuevo = lider()
        res = cl.pedir(f"RESERVAR {nuevo_id()} 1 1", reintentos=20)
        print(f"[despierta] líder {l}, réplica congelada {r} (logs {largos_antes}); después de despertar el líder es {nuevo}; escritura siguiente: {res}")
        p, _ = verificar(c, "despierta", esperar=False)
        if nuevo != l:
            p.append(f"la réplica que despertó cambió el líder ({l} -> {nuevo})")
        if not res.startswith("OK RESERVA"):
            p.append(f"el cluster no puede escribir después: {res}")
        return p
    finally:
        c.cerrar()


ESC["despierta"] = replica_despierta


def carga_compras():
    """16 clientes compran sin pausa durante 6 s; mide compras por segundo y sockets en TIME_WAIT hacia los mocks."""
    c = Cluster("carga")
    try:
        esperar_lider()
        fin = time.time() + 6; res = defaultdict(int); lock = threading.Lock()

        def cliente(k):
            cl = Cliente(); n = 0
            while time.time() < fin:
                n += 1; r = cl.pedir(f"RESERVAR {nuevo_id()} 1 1")
                if not r.startswith("OK RESERVA"):
                    with lock: res["reservar " + r[:20]] += 1
                    continue
                r = cl.pedir(f"COMPRAR {r.split()[2]} op-{k}-{n} a@mail 10")
                with lock: res[" ".join(r.split()[:2] + r.split()[4:5])] += 1
            cl.cerrar()
        hs = [threading.Thread(target=cliente, args=(k,)) for k in range(16)]
        t0 = time.time(); [h.start() for h in hs]; [h.join() for h in hs]; dur = time.time() - t0
        a_mocks = time_wait_hacia(PAGOS, MAIL)
        conf = res.get("OK RESERVA CONFIRMADA", 0)
        print(f"[carga] {conf} compras confirmadas en {dur:.1f} s ({conf/dur:.0f}/s); respuestas {dict(res)}; sockets en TIME_WAIT hacia los mocks: {a_mocks}")
        p, _ = verificar(c, "carga", permitir_pendientes=True)
        return p
    finally:
        c.cerrar()


ESC["carga"] = carga_compras


if __name__ == "__main__":
    total = {}
    for e in sys.argv[3:]:
        try:
            total[e] = ESC[e]()
        except Exception as ex:
            total[e] = [f"el escenario falló: {ex!r}"]
            traceback.print_exc()
            print(f"[{e}] ERROR {ex!r}")
    print("\nRESUMEN")
    for e, p in total.items():
        print(f"  {e}: {'OK' if not p else str(len(p)) + ' problema(s)'}")
