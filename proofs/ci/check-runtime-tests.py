#!/usr/bin/env python3
"""Require observed success for every reviewed Rust regression oracle."""
import json
from pathlib import Path
import re
import sys


def verify(catalogue, output):
    required={check['id'] for row in catalogue['requirements'] for check in row['implementation_checks'] if check['path'].endswith('.rs')}
    if not required:raise ValueError('required Rust regression inventory is empty')
    passed=set(re.findall(r'^test ([^\s]+) \.\.\. ok$',output,re.M))
    missing=sorted(name for name in required if not any(test==name or test.endswith('::'+name) for test in passed))
    if missing:raise ValueError('required regression did not execute successfully: '+', '.join(missing))


if __name__=='__main__':
    verify(json.loads(Path(sys.argv[1]).read_text()),Path(sys.argv[2]).read_text())
