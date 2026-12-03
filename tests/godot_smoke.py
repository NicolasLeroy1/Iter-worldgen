"""Run the optional integration check without importing assets into the user's Godot project."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from studio.engine import PACKAGE, native_binary


def run(executable):
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        project = root / "project"
        shutil.copytree(PACKAGE / "bindings/godot", project / "worldgen/bindings/godot")
        shutil.copyfile(Path(__file__).with_suffix(".gd"), project / "check.gd")
        (project / "project.godot").write_text('config_version=5\n[application]\nconfig/name="Worldgen check"\n')
        env = dict(os.environ, ITER_WORLDGEN_BIN=str(native_binary()), XDG_CACHE_HOME=str(root / "cache"),
                   XDG_DATA_HOME=str(root / "data"), XDG_CONFIG_HOME=str(root / "config"))
        command = [executable, "--headless", "--path", project]
        subprocess.run([*command, "--editor", "--import"], env=env, check=True, timeout=90)
        subprocess.run([*command, "--script", "res://check.gd"], env=env, check=True, timeout=30)
