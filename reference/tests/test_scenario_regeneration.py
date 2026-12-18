# reference/tests/test_scenario_regeneration.py
import subprocess
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]

def test_scenario_regeneration():
    scripts = ROOT / "vectors" / "scripts.json"
    original = scripts.read_text()

    subprocess.run(
        [sys.executable, str(ROOT / "tools" / "generate_scenarios.py")],
        check=True,
        cwd=ROOT,
    )

    regenerated = scripts.read_text()
    assert original == regenerated, "Scenario regeneration is not byte-identical!"