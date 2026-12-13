#!/usr/bin/env python3
"""Installed authority service. Requests contain only an exact Git revision.

Never run this service from a candidate checkout. Its config, recipes, binaries,
mirror and private persistent state are administrator-owned trust inputs.
"""
import argparse
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import socket
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location('runner', HERE / 'run.py')
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


def export_revision(mirror, revision, target):
    if not isinstance(revision, str) or not re.fullmatch(r'[0-9a-f]{40}|[0-9a-f]{64}', revision):
        raise ValueError('request must identify one full lowercase Git commit')
    resolved = runner.run(['git', '--git-dir', str(mirror), 'rev-parse', '--verify', revision+'^{commit}'], text=True).strip()
    if resolved != revision:
        raise ValueError('revision is not an exact commit identity')
    archive = runner.run(['git', '--git-dir', str(mirror), 'archive', '--format=tar', revision])
    with tarfile.open(fileobj=io.BytesIO(archive)) as stream:
        entries = stream.getmembers()
        for entry in entries:
            path = Path(entry.name)
            if path.is_absolute() or '..' in path.parts or not (entry.isfile() or entry.isdir()):
                raise ValueError('candidate contains a symlink, special file or invalid path')
        stream.extractall(target, members=entries, filter='data')


def validate_request(request):
    if not isinstance(request, dict) or set(request) != {'revision'}:
        raise ValueError('only a revision may be submitted; policy, recipes and artifact claims are server-owned')
    return request['revision']


def execute(config, request):
    revision = validate_request(request)
    policy_path = Path(config['runner_policy'])
    policy = json.loads(policy_path.read_text())
    portable = json.loads(Path(config['validation_policy']).read_text())
    if set(policy.get('specifications', {})) != set(runner.SPECIFICATIONS):
        raise ValueError('installed policy omits the required specification inventory')
    if not policy.get('oracles'):
        raise ValueError('installed policy omits required regression oracle pins')
    if set(portable['required_checks']) != {c['id'] for c in policy['checks']}:
        raise ValueError('installed runner and validation policies disagree')
    state = Path(policy['state'])
    # Missing state is not silently treated as a first run after disk loss.
    marker = state / 'authority.json'
    expected = {'version':1, 'public_key':policy['public_key']}
    if not marker.is_file() or json.loads(marker.read_text()) != expected:
        raise ValueError('persistent authority state is missing or belongs to another key')
    with tempfile.TemporaryDirectory(prefix='commonty-ci-service-') as temporary:
        work = Path(temporary)
        source = work / 'source'; source.mkdir()
        export_revision(config['mirror'], revision, source)
        runs = runner.dispatch(source, policy_path, verified_revision=revision)
        producer = runs[portable['artifact_check']]
        plan = state / producer['input_digest'] / 'plan'
        candidate = runner.run([policy['attestor'], 'candidate', str(plan)])
        (work/'candidate.json').write_bytes(candidate)
        (work/'runs.json').write_bytes(runner.canonical(runs))
        runner.run([policy['attestor'], 'aggregate', config['validation_policy'], str(work/'candidate.json'),
                    str(work/'runs.json'), policy['key_file'], str(state), str(work/'bundle.json')])
        return json.loads((work/'bundle.json').read_text())


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--config',type=Path,required=True)
    parser.add_argument('--initialize-state',action='store_true')
    args=parser.parse_args(); config=json.loads(args.config.read_text())
    if args.initialize_state:
        policy=json.loads(Path(config['runner_policy']).read_text()); state=Path(policy['state'])
        state.mkdir(mode=0o700,parents=True,exist_ok=False)
        with (state/'authority.json').open('x') as marker:
            json.dump({'version':1,'public_key':policy['public_key']},marker); marker.flush();os.fsync(marker.fileno())
        return
    endpoint=Path(config['socket'])
    if endpoint.exists(): endpoint.unlink()
    with socket.socket(socket.AF_UNIX) as server:
        server.bind(str(endpoint)); endpoint.chmod(0o660); server.listen(8)
        while True:
            connection,_=server.accept()
            with connection:
                connection.settimeout(30)
                try:
                    stream=connection.makefile('rb')
                    data=stream.readline(4097)
                    if len(data)>4096 or not data.endswith(b'\n'): raise ValueError('invalid request framing')
                    result={'bundle':execute(config,json.loads(data))}
                except Exception as error:
                    result={'error':str(error)}
                connection.sendall(runner.canonical(result)+b'\n')


if __name__=='__main__': main()
