"""Exercise real short-lived Windows processes, never Cargo or the product."""

import json
from pathlib import Path
import subprocess
import sys
import unittest

METER = Path(__file__).resolve().parents[1] / "measure-native-iteration.py"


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
        for args in (("noop", sys.executable), ("unknown", "--", sys.executable), ("noop", "--")):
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


if __name__ == "__main__":
    unittest.main()
