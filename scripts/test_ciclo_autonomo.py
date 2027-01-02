#!/usr/bin/env python3
"""Tests del harness de ciclo autónomo (sin puente: material y guardas).

El ciclo completo contra el puente real se ejecuta con
`python3 scripts/ciclo_autonomo.py` y deja evidencia.json fuera del repo.
"""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ciclo_autonomo as ciclo


class MaterialSintetico(unittest.TestCase):
    def test_y4m_determinista_y_escena(self):
        with tempfile.TemporaryDirectory() as d:
            a = ciclo.generar_y4m(Path(d) / "a.y4m")
            b = ciclo.generar_y4m(Path(d) / "b.y4m")
            self.assertEqual(a["sha256"], b["sha256"])
            datos = (Path(d) / "a.y4m").read_bytes()
            self.assertTrue(datos.startswith(b"YUV4MPEG2 W160 H90 F30:1"))
            self.assertEqual(datos.count(b"FRAME\n"), 90)

    def test_wav_determinista(self):
        with tempfile.TemporaryDirectory() as d:
            a = ciclo.generar_wav(Path(d) / "a.wav")
            b = ciclo.generar_wav(Path(d) / "b.wav")
            self.assertEqual(a["sha256"], b["sha256"])
            datos = (Path(d) / "a.wav").read_bytes()
            self.assertTrue(datos.startswith(b"RIFF"))
            # 3 s estéreo PCM16 48 kHz + cabecera canónica.
            self.assertEqual(len(datos), 44 + 3 * 48000 * 4)


class Guardas(unittest.TestCase):
    def test_workdir_dentro_del_repo_rechazado(self):
        with self.assertRaises(ciclo.FalloCiclo):
            ciclo.preparar_workdir(ciclo.REPO / "ciclo-evidencia", False)

    def test_force_solo_con_marca(self):
        with tempfile.TemporaryDirectory() as d:
            wd = Path(d) / "wd"
            wd.mkdir()
            (wd / "ajeno.txt").write_text("no tocar")
            with self.assertRaises(ciclo.FalloCiclo):
                ciclo.preparar_workdir(wd, True)
            self.assertTrue((wd / "ajeno.txt").exists())

    def test_dims_q_completas(self):
        dims = ciclo.dims_q(0.5, {"perdida": 0.2})
        self.assertEqual(len(dims), 22)
        self.assertEqual(dims["perdida"], 0.2)



class DeltaCliente(unittest.TestCase):
    def _viejo(self):
        v = {"v": 1, "ok": 1, "r": 3, "h": "aaaaaaaa", "u": 1, "rd": 0,
             "pf": [1920, 1080, 30, 1], "sel": None, "as": ["a1", "a2"],
             "tr": [[1, "v", [[101, 0, 0, 90, 0, 0], [102, 1, 90, 90, 0, 1]]],
                    [2, "a", [[201, 1, 0, 180, 0, 0]]]],
             "abn": 2, "ctx": None, "meta": "antes",
             "pm": [["color|proyecto|exposure", 0.0],
                    ["intent|proyecto|meta", "antes"]]}
        v["sh"] = ciclo.hash_estado(v)
        return v

    def test_aplicar_delta_reconstruye_e_idempotente(self):
        viejo = self._viejo()
        delta = {"r": 5, "h": "bbbbbbbb", "u": 2, "rd": 1, "abn": 4,
                 "ch": [["pf", [1280, 720, 30, 1]], ["ctx", {"ws": "color"}],
                        ["meta", "despues"], ["sel", 102],
                        ["as", ["a2", "a1"]],
                        ["tr~", 2, "v"], ["c~", 1, [102, 1, 90, 45, 10, 0]],
                        ["c-", 1, 101], ["c+", 1, [103, 1, 135, 45, 0, 0]],
                        ["c-", 2, 201], ["c+", 2, [202, 0, 0, 60, 0, 0]],
                        ["pm-", "color|proyecto|exposure"],
                        ["pm~", "intent|proyecto|meta", "despues"],
                        ["pm+", "audio|proyecto|gain_db", -3.0],
                        ["trord", [2, 1]], ["cord", 1, [102, 103]],
                        ["pmord", ["audio|proyecto|gain_db",
                                   "intent|proyecto|meta"]]]}
        nuevo = ciclo.aplicar_delta(viejo, delta)
        self.assertIsNotNone(nuevo)
        self.assertEqual(nuevo["r"], 5)
        self.assertEqual([t[0] for t in nuevo["tr"]], [2, 1])
        self.assertEqual([c[0] for c in nuevo["tr"][1][2]], [102, 103])
        self.assertEqual(nuevo["pm"][0][0], "audio|proyecto|gain_db")
        self.assertEqual(nuevo["sh"], ciclo.hash_estado(nuevo))
        # Idempotente y delta ajeno rechazado sin adivinar.
        self.assertEqual(ciclo.aplicar_delta(nuevo, delta), nuevo)
        self.assertIsNone(ciclo.aplicar_delta(
            viejo, {"r": 9, "ch": [["c+", 99, [1, 0, 0, 1, 0, 0]]]}))

    def test_hash_estado_canonico_sin_transporte(self):
        v = self._viejo()
        con_transporte = {**v, "m": {"b": 1}, "snap": 1, "ab": []}
        self.assertEqual(ciclo.hash_estado(con_transporte), v["sh"])


class PuenteDeltaFalso(unittest.TestCase):
    def _puente(self, respuestas):
        puente = ciclo.Puente("http://127.0.0.1:1")
        cola = list(respuestas)

        def get_falso(ruta):
            puente.rutas = getattr(puente, "rutas", []) + [ruta]
            return cola.pop(0)
        puente.get = get_falso
        return puente

    def _snapshot(self, r=0, pm=None):
        st = {"v": 1, "ok": 1, "r": r, "h": "aaaaaaaa", "u": 0, "rd": 0,
              "pf": [1920, 1080, 30, 1], "sel": None, "as": ["a1"],
              "tr": [[1, "v", [[101, 0, 0, 90, 0, 0]]]],
              "abn": 0, "ctx": None, "meta": None, "snap": 1, "delta": 0}
        if pm:
            st["pm"] = pm
        st["sh"] = ciclo.hash_estado(st)
        return st

    def test_rev_snapshot_luego_delta_verificado(self):
        st0 = self._snapshot()
        nuevo = ciclo.aplicar_delta(
            ciclo.estado_nucleo(st0),
            {"r": 1, "h": "bbbbbbbb", "u": 1, "rd": 0, "abn": 0,
             "ch": [["pm+", "color|proyecto|exposure", 0.3]]})
        delta = {"v": 1, "ok": 1, "r": 1, "from": 0, "delta": 1,
                 "h": "bbbbbbbb", "u": 1, "rd": 0, "abn": 0,
                 "sh": nuevo["sh"],
                 "ch": [["pm+", "color|proyecto|exposure", 0.3]], "ab": []}
        vacio = {**delta, "from": 1, "ch": []}
        puente = self._puente([(200, st0), (200, delta), (200, vacio)])
        self.assertEqual(puente.rev(), 0)
        self.assertEqual(puente.rev(), 1)
        self.assertEqual(puente.estado, nuevo)
        self.assertEqual(puente.rev(), 1)
        self.assertEqual(puente.rutas[1], "/api/ai/state?since=0&ab=0")
        self.assertEqual(puente.sync["snapshots"], 1)
        self.assertEqual(puente.sync["deltas"], 2)
        self.assertEqual(puente.sync["deltas_vacios"], 1)
        self.assertEqual(puente.sync["sh_fallo"], 0)

    def test_sh_no_casa_cae_a_snapshot_contado(self):
        st0 = self._snapshot()
        delta_malo = {"v": 1, "ok": 1, "r": 1, "from": 0, "delta": 1,
                      "h": "bbbbbbbb", "u": 1, "rd": 0, "abn": 0,
                      "sh": "0000000000000000",
                      "ch": [["pm+", "color|proyecto|exposure", 0.3]],
                      "ab": []}
        st1 = self._snapshot(r=1, pm=[["color|proyecto|exposure", 0.3]])
        puente = self._puente([(200, st0), (200, delta_malo), (200, st1)])
        puente.rev()
        self.assertEqual(puente.rev(), 1)
        self.assertEqual(puente.sync["sh_fallo"], 1)
        self.assertEqual(puente.sync["snapshots"], 2)
        self.assertEqual(puente.estado["pm"],
                         [["color|proyecto|exposure", 0.3]])

    def test_ecap_have_solo_para_evidencia_conocida(self):
        puente = ciclo.Puente("http://127.0.0.1:1")
        enviados = []

        def post_falso(ruta, cuerpo, timeout=60):
            enviados.append(cuerpo)
            return 200, {"ok": 1, "r": 0, "firmas": [],
                         "ev": ["a" * 64, 100, 0, 0]}
        puente.post = post_falso
        puente.ecap("ref.get", {})
        self.assertNotIn("have", enviados[0]["a"])
        puente.ecap("ref.get", {})
        self.assertEqual(enviados[1]["a"]["have"], ["a" * 16])
        # Otra clave de evidencia no hereda el have ajeno.
        puente.ecap("ref.get", {"id": "otra"})
        self.assertNotIn("have", enviados[2]["a"])


if __name__ == "__main__":
    unittest.main()
