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


if __name__ == "__main__":
    unittest.main()
