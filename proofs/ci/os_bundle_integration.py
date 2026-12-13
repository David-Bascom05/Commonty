#!/usr/bin/env python3
"""Exercise OS descriptor construction against actual immutable Nix roots.

This uses a minimal store-root fixture, not a claim to boot a production image.
No key is generated and no release evidence is signed by this test.
"""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile
import build_service
import run as runner


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--nixpkgs',required=True)
    parser.add_argument('--manifest-tool',required=True)
    parser.add_argument('--attestor',required=True)
    args=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='ci-os-descriptor-') as directory:
        root=Path(directory);system=root/'system'
        (system/'etc/commonty-ci').mkdir(parents=True)
        (system/'etc/commonty').mkdir()
        (system/'etc/commonty-ci/release-policy.json').write_text('{}')
        (system/'etc/commonty/update-state-protocol').write_text('3\n')
        (system/'payload').write_text('actual fixture bytes')
        system_path=runner.add(system)
        source=root/'source';source.mkdir();(source/'input').write_text('fixture')
        source_path=runner.add(source)
        metadata={'revision':'a'*40,'kind':'os-manifest','manifestTool':args.manifest_tool}
        expression=root/'build.nix'
        expression.write_text('''{ source, revision, policy }:
let pkgs = import (builtins.storePath %s) {};
    root = builtins.storePath %s;
in pkgs.runCommand "ci-os-descriptor-fixture" {} ''
  mkdir -p "$out/validators"
  printf '%%s' '%s' > "$out/build-metadata.json"
  printf '%%s' '{"fixture":"${root}"}' > "$out/systems.json"
''
''' % (runner.nix_string(args.nixpkgs),runner.nix_string(system_path),json.dumps(metadata,separators=(',',':'))))
        config={'work':str(root),'plans':{'fixture':{'expression':str(expression),
            'sha256':hashlib.sha256(expression.read_bytes()).hexdigest(),'public_policy':str(system/'etc/commonty-ci/release-policy.json'),
            'manifest_tool':args.manifest_tool,'artifact_ids':['os/fixture']}}}
        result=build_service.build(config,{'source':source_path,'revision':'a'*40,'plan':'fixture'})
        output=Path(result['bundle'])
        descriptor=json.loads((output/'fixture.json').read_text())
        assert descriptor['system']==system_path
        assert descriptor['update_state_protocol']==3
        assert descriptor['validation_policy']==runner.sha(b'{}')
        assert descriptor['bytes']>0 and len(descriptor['closure'])==64
        plan={'schema':1,'check':'os-build','kind':'artifact','derivation':'/nix/store/fixture.drv',
              'output':str(output),'policy':'0'*64,'runner':'0'*64,
              'inputs':{'revision':'a'*40,'artifact_ids':['os/fixture']}}
        (root/'plan.json').write_bytes(runner.canonical(plan))
        candidate=json.loads(runner.run([args.attestor,'candidate',str(root/'plan.json')]))
        assert candidate['artifacts']=={'os/fixture':runner.sha(runner.canonical(descriptor))}
        print('PASS: actual Nix closure descriptor, installed policy bytes and updater protocol bound to independently hashed OS artifact')

if __name__=='__main__':main()
