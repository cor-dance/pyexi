import json
import os
from pathlib import Path
import subprocess
import sys
import tomllib

from setuptools import Extension, setup
from setuptools.command.build_ext import build_ext


class BuildExtension(build_ext):
    def build_extension(self, ext):
        command = [
            "cargo", "rustc", "--locked", "--release",
            "--target-dir", str(Path(self.build_temp).resolve() / "cargo"),
            "--lib", "--crate-type", "staticlib",
            "--message-format=json-render-diagnostics",
        ]
        result = subprocess.run(command, check=True,
                                stdout=subprocess.PIPE, text=True)
        for line in result.stdout.splitlines():
            artifact = json.loads(line)
            if artifact["reason"] != "compiler-artifact":
                continue
            if artifact["target"]["name"] == "pyexi":
                ext.extra_objects = [
                    path for path in artifact["filenames"]
                    if Path(path).suffix in (".a", ".lib")
                ]
                break
        if not ext.extra_objects:
            raise RuntimeError("Cargo did not produce the CPython bindings archive")
        ext.depends.extend(ext.extra_objects)
        super().build_extension(ext)


libraries = ["m", "pthread"] if os.name == "posix" else []
link_args = []
if sys.platform.startswith("linux"):
    libraries.extend(["dl", "rt", "util"])
    # The assembly in the psm crate does not say that it needs no executable
    # stack, and Linux may refuse to load a module that asks for one.
    link_args.append("-Wl,-z,noexecstack")

manifest = Path(__file__).with_name("Cargo.toml").read_text("utf-8")

setup(
    version=tomllib.loads(manifest)["package"]["version"],
    packages=[],
    ext_modules=[
        Extension("exi", ["python/cpython.c"], depends=["python/exi_py_ffi.h"],
                  libraries=libraries, extra_link_args=link_args),
    ],
    cmdclass={"build_ext": BuildExtension},
)
