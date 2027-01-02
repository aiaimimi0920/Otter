"""Exercise real short-lived Windows processes, never Cargo or the product."""

import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import unittest
from unittest import mock

METER = Path(__file__).resolve().parents[1] / "measure-native-iteration.py"
if sys.platform == "win32":
    sys.path[:0] = [str(METER.parent / name) for name in ("dev", "native-angle")]
    import iteration_load as load


@unittest.skipUnless(sys.platform == "win32", "Win32 Job accounting")
class NativeIterationTests(unittest.TestCase):
    def invoke(self, *args):
        return subprocess.run([sys.executable, "-B", "-I", METER, *args], timeout=45,
                              capture_output=True, text=True, check=False)

    def test_cpu_and_memory_include_a_completed_grandchild(self):
        child = "memory=bytearray(32*1024*1024); sum(memory)"
        program = ("import subprocess, sys; subprocess.run([sys.executable, '-B', '-I', '-c', "
                   f"{child!r}], check=True)")
        result = self.invoke("core", "--", sys.executable, "-I", "-B", "-c", program)
        self.assertEqual(result.returncode, 0, result)
        report = json.loads(result.stdout.splitlines()[-1])
        self.assertEqual((report["scenario"], report["status"], report["exitCode"]), ("core", "exited", 0))
        self.assertGreaterEqual(report["processCount"], 2)
        self.assertGreater(report["wallSeconds"], 0)
        self.assertGreater(report["cpuSeconds"], 0)
        self.assertGreaterEqual(report["peakCommitBytes"], 32 * 1024 ** 2)

    def test_exit_code_streams_and_literal_arguments_survive(self):
        value = 'sentinel & | %PATH% "quoted"'
        program = (f"import sys; assert sys.argv[1:] == [{value!r}, '']; "
                   "sys.stdout.write('out'); sys.stderr.write('err'); sys.exit(37)")
        result = self.invoke("test", "--", sys.executable, "-I", "-B", "-c", program, value, "")
        self.assertEqual(result.returncode, 37, result)
        output, receipt = result.stdout.splitlines()
        self.assertEqual((output, result.stderr), ("out", "err"))
        self.assertNotIn("sentinel", receipt)
        self.assertEqual(json.loads(receipt)["exitCode"], 37)

    def test_invalid_invocations_never_execute_or_echo_arguments(self):
        for args in (("noop", sys.executable), ("unknown", "--", sys.executable), ("noop", "--"),
                     ("host", "--low-load", "--", sys.executable), ("test", "--low-load", "--")):
            with self.subTest(args=args):
                result = self.invoke(*args)
                self.assertEqual(result.returncode, 2)
                self.assertNotIn(sys.executable, result.stderr)
                self.assertEqual(result.stdout, "")

    def test_launch_failure_records_no_fake_counters_or_private_values(self):
        for command in ("sentinel.bat", r"Z:\sentinel.exe", r"\\invalid\share\sentinel.exe"):
            with self.subTest(command=command):
                result = self.invoke("ui", "--", command, "private-value")
                self.assertEqual(result.returncode, 125)
                self.assertNotRegex(result.stdout + result.stderr, "sentinel|private-value")
                report = json.loads(result.stdout)
                self.assertEqual(report["status"], "measurement-failed")
                for field in ("peakCommitBytes", "cpuSeconds", "processCount", "exitCode"):
                    self.assertIsNone(report[field])


@unittest.skipUnless(sys.platform == "win32", "Windows load counters")
class LoadTests(unittest.TestCase):
    def setUp(self):
        self.clock = 0
        self.report = {}
        self.guard = load.LoadGuard(self.report)
        patch = mock.patch.object(load, "time")
        clock = patch.start()
        self.addCleanup(patch.stop)
        clock.monotonic.side_effect = lambda: self.clock
        clock.sleep.side_effect = self.advance

    def advance(self, seconds):
        self.clock += seconds

    def point(self, own=0, free=6, compiler=False, idle=70):
        return load.Sample(100 * self.clock, idle * self.clock, own, free * 1024**3, compiler)

    def admit(self):
        with mock.patch.object(load, "sample", side_effect=self.point):
            self.guard.admit(timeout=3)

    def test_admission_restarts_after_compiler_cpu_and_memory_pressure(self):
        def busy():
            return self.point(compiler=self.clock == 2, free=5 if self.clock == 5 else 8,
                              idle=68 if self.clock == 8 else 70)
        with mock.patch.object(load, "sample", side_effect=busy):
            self.guard.admit(timeout=12)
        self.assertEqual(self.report["admissionSeconds"], 11)
        self.assertEqual(len(self.report["admissionCpuPct"]), 3)

    def test_busy_timeout_never_admits_or_reports_low_load(self):
        with mock.patch.object(load, "sample", side_effect=lambda: self.point(compiler=True)):
            with self.assertRaises(TimeoutError):
                self.guard.admit(timeout=5)
        self.assertFalse(self.report["lowLoad"])
        self.assertEqual(self.report["admissionSeconds"], 5)
        self.assertTrue(self.report["lastAdmissionCompiler"])

    def test_cli_never_launches_on_timeout_or_masks_a_test_failure(self):
        spec = importlib.util.spec_from_file_location("meter", METER)
        meter = importlib.util.module_from_spec(spec)
        with mock.patch.object(sys, "path", sys.path.copy()):
            spec.loader.exec_module(meter)
            for timeout, code, expected in ((True, None, 125), (False, 0, 125), (False, 37, 37)):
                with (
                    self.subTest(timeout=timeout, code=code),
                    mock.patch.object(load.LoadGuard, "admit", side_effect=TimeoutError if timeout else None),
                    mock.patch.object(meter, "measure") as run,
                    mock.patch("builtins.print") as output,
                ):
                    run.side_effect = lambda args, report, guard: report.update(exitCode=code, status="exited")
                    result = meter.main(["test", "--low-load", "--", "placeholder.exe"])
                    receipt = json.loads(output.call_args.args[0])
                    self.assertEqual(result, expected)
                    self.assertEqual(receipt["exitCode"], code)
                    self.assertFalse(receipt["lowLoad"])
                    if timeout:
                        run.assert_not_called()
                        self.assertEqual(receipt["status"], "admission-timeout")
                        self.assertIsNone(receipt["wallSeconds"])
                    else:
                        run.assert_called_once()

    def test_completed_children_do_not_count_as_background(self):
        self.admit()
        self.advance(3)
        with mock.patch.object(load, "sample", return_value=self.point(own=180, idle=40)):
            self.guard.observe(1, final=True)
        self.assertEqual(self.report["backgroundCpuPct"], 30)
        self.assertTrue(self.report["lowLoad"])

    def test_busy_interval_or_counter_error_invalidates_without_cancelling(self):
        for event in (dict(compiler=True), dict(free=5), dict(idle=60), None):
            with self.subTest(event=event):
                self.report = {}
                self.guard = load.LoadGuard(self.report)
                self.clock = 0
                self.admit()
                self.advance(1)
                value = self.point(**event) if event else OSError()
                with mock.patch.object(load, "sample", side_effect=[value]):
                    self.assertTrue(self.guard.observe(1))
                self.advance(5)
                with mock.patch.object(load, "sample", return_value=self.point()):
                    self.guard.observe(1, final=True)
                self.assertFalse(self.report["lowLoad"])


if __name__ == "__main__":
    unittest.main()
