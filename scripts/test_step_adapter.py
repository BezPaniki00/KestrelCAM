"""Check the external-runtime failure path without requiring OCP imports."""
import subprocess
import sys
import unittest
import uuid
from pathlib import Path


class StepAdapterTests(unittest.TestCase):
    def test_missing_backend_has_actionable_error(self):
        root = Path(__file__).resolve().parents[1]
        adapter = root / "openmill-core/src/import/step_mesh.py"
        output = root / f".step-test-{uuid.uuid4().hex}.stl"
        try:
            # -S deliberately disables site packages in the child, so the
            # same test works on machines that already have OCP installed.
            result = subprocess.run(
                [sys.executable, "-I", "-S", str(adapter),
                 str(root / "openmill-core/tests/fixtures/box_mm.step"),
                 str(output), "0.05", "0.2", "2000000"],
                capture_output=True, text=True, timeout=15,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("Install dependencies", result.stderr)
            self.assertIn("requirements-step.txt", result.stderr)
            self.assertFalse(output.exists())
        finally:
            if output.exists():
                output.unlink()


if __name__ == "__main__":
    unittest.main(verbosity=2)
