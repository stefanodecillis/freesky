#!/usr/bin/env python3
"""Runs discovered unittest test methods across worker processes."""

import concurrent.futures
import os
import subprocess
import sys
import unittest


def collect(suite):
    names = []
    for item in suite:
        if isinstance(item, unittest.TestSuite):
            names.extend(collect(item))
        else:
            names.append(item.id())
    return names


def run_chunk(start_dir, chunk):
    env = os.environ.copy()
    existing = env.get("PYTHONPATH")
    env["PYTHONPATH"] = f"{start_dir}{os.pathsep}{existing}" if existing else start_dir
    return subprocess.run(
        [sys.executable, "-m", "unittest", "-v", *chunk],
        capture_output=True,
        text=True,
        env=env,
    )


def main():
    if len(sys.argv) < 2 or len(sys.argv) > 3:
        sys.exit(f"Usage: {sys.argv[0]} START_DIR [PATTERN]")
    start_dir = os.path.abspath(sys.argv[1])
    pattern = sys.argv[2] if len(sys.argv) == 3 else "test*.py"

    loader = unittest.TestLoader()
    tests = collect(loader.discover(start_dir, pattern=pattern, top_level_dir=start_dir))
    if not tests:
        sys.exit(f"No tests discovered in {start_dir} matching {pattern}")

    workers = min(len(tests), max(1, min(4, os.cpu_count() or 1)))
    chunks = [tests[i::workers] for i in range(workers)]

    failed = False
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        futures = [pool.submit(run_chunk, start_dir, chunk) for chunk in chunks]
        for future in futures:
            result = future.result()
            if result.stdout:
                sys.stdout.write(result.stdout)
            if result.stderr:
                sys.stderr.write(result.stderr)
            if result.returncode != 0:
                failed = True

    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
