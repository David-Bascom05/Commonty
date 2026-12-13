#!/usr/bin/env python3
"""Unprivileged evaluator for installed build plans; never runs as the signer.

The systemd unit hides authority state and keys. Candidate Nix is evaluated only
here. Plans and artifact names are installed administrator-owned configuration;
requests supply an immutable source root and its verified commit, never code or
an expression. Build output is imported into the shared immutable Nix store.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import socket
import struct
import subprocess
import tempfile


def run(args, **kwargs):
    result=subprocess.run(args,capture_output=True,**kwargs)
    if result.returncode:
        error=result.stderr if isinstance(result.stderr,str) else result.stderr.decode(errors="replace")
        raise RuntimeError(f"build command failed ({result.returncode}): {error[-8192:]}")
    return result.stdout


def validate_request(request, config):
    if not isinstance(request,dict) or set(request)!={'source','revision','plan'}:
        raise ValueError('expected only source, revision and installed plan identity')
    if not re.fullmatch(r'/nix/store/[a-z0-9]{32}-[^/]+',request['source']):
        raise ValueError('source must be one immutable Nix store root')
    if not Path(request['source']).is_dir(): raise ValueError('source is missing')
    if not re.fullmatch(r'[a-f0-9]{40}|[a-f0-9]{64}',request['revision']):
        raise ValueError('source revision must be a complete commit identity')
    if request['plan'] not in config['plans']: raise ValueError('unknown installed build plan')
    return config['plans'][request['plan']]


def build(config, request):
    plan=validate_request(request,config)
    # The expression belongs to installed policy. It receives the immutable
    # candidate and returns { artifacts = { name = { path; encoding; }; };
    # validators = { name = driverClosure; }; }. No authority key is available.
    expression=Path(plan['expression'])
    if hashlib.sha256(expression.read_bytes()).hexdigest()!=plan['sha256']:
        raise ValueError('installed build expression changed')
    with tempfile.TemporaryDirectory(prefix='build-',dir=config['work']) as temporary:
        result=Path(temporary)/'result'
        args=['nix-build','--no-out-link',str(expression),'--argstr','source',request['source'],
              '--argstr','revision',request['revision'],'--argstr','policy',plan['public_policy']]
        if 'parameters' in plan: args += ['--argstr','parameters',json.dumps(plan['parameters'],sort_keys=True)]
        paths=run(args,text=True).splitlines()
        if len(paths)!=1: raise ValueError('build plan must return exactly one bundle')
        bundle=Path(paths[0])
        if not re.fullmatch(r'/nix/store/[a-z0-9]{32}-[^/]+',str(bundle)):
            raise ValueError('build did not return an immutable store root')
        metadata=bundle/'build-metadata.json'
        if metadata.is_file():
            meta=json.loads(metadata.read_text())
            if meta != {'revision':request['revision'],'kind':'os-manifest','manifestTool':plan['manifest_tool']}:
                raise ValueError('unexpected OS manifest instruction')
            systems=json.loads((bundle/'systems.json').read_text())
            manifest_args=[plan['manifest_tool'],'manifest','--rev',request['revision']]
            manifest_args += [name+'='+path for name,path in sorted(systems.items())]
            build=json.loads(run(manifest_args))
            if build['rev']!=request['revision'] or set(build['boxes'])!=set(systems):
                raise ValueError('OS descriptor inventory changed')
            result.mkdir()
            entries={}
            for name,descriptor in build['boxes'].items():
                if descriptor['system']!=systems[name]: raise ValueError('OS descriptor root changed')
                filename=name+'.json'
                (result/filename).write_text(json.dumps(descriptor,sort_keys=True,separators=(',',':')))
                entries['os/'+name]={'path':filename,'encoding':'json'}
            (result/'artifacts.json').write_text(json.dumps(entries,sort_keys=True))
            (result/'validators').symlink_to(bundle/'validators')
            bundle=Path(run(['nix-store','--add',str(result)],text=True).strip())
        manifest=json.loads((bundle/'artifacts.json').read_text())
        if set(manifest)!=set(plan['artifact_ids']): raise ValueError('built artifact inventory mismatch')
        # Bind the service result to what was requested, including the reviewed
        # recipe and public validation policy; the signer independently hashes
        # every artifact and its complete transitive store closure.
        return {'source':request['source'],'revision':request['revision'],'plan':request['plan'],
                'expression_sha256':plan['sha256'],'bundle':str(bundle)}


def request(socket_path, request, expected_uid):
    with socket.socket(socket.AF_UNIX) as client:
        client.connect(str(socket_path))
        _,uid,_=struct.unpack('3i',client.getsockopt(socket.SOL_SOCKET,socket.SO_PEERCRED,12))
        if uid!=expected_uid: raise ValueError('unexpected build service identity')
        client.sendall(json.dumps(request,separators=(',',':')).encode()+b'\n')
        stream=client.makefile('rb');data=stream.readline(1024*1024+1)
        if len(data)>1024*1024 or not data.endswith(b'\n'): raise ValueError('invalid build service response')
        response=json.loads(data)
        if 'error' in response: raise RuntimeError(response['error'])
        result=response['result']
        if any(result[k]!=request[k] for k in ('source','revision','plan')):
            raise ValueError('build service response is for different inputs')
        return result


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--config',type=Path,required=True)
    args=parser.parse_args();config=json.loads(args.config.read_text())
    if os.getuid()==0 or os.getuid()==config['authority_uid']:
        raise ValueError('evaluator must use a separate unprivileged UID')
    Path(config['work']).mkdir(mode=0o700,parents=True,exist_ok=True)
    endpoint=Path(config['socket'])
    if endpoint.exists(): endpoint.unlink()
    with socket.socket(socket.AF_UNIX) as server:
        server.bind(str(endpoint));endpoint.chmod(0o660);server.listen(8)
        while True:
            client,_=server.accept()
            with client:
                _,uid,_=struct.unpack('3i',client.getsockopt(socket.SOL_SOCKET,socket.SO_PEERCRED,12))
                try:
                    if uid!=config['authority_uid']: raise ValueError('only the installed authority may request builds')
                    data=client.makefile('rb').readline(4097)
                    if len(data)>4096 or not data.endswith(b'\n'): raise ValueError('invalid request')
                    response={'result':build(config,json.loads(data))}
                except Exception as error: response={'error':str(error)}
                client.sendall(json.dumps(response,separators=(',',':')).encode()+b'\n')

if __name__=='__main__':main()
