#!/usr/bin/env python3
"""Generate reviewable installed policy from public tool paths and an admin key.

Does not generate/read a private key, initialize state, install services or
publish. The generated policies must be provisioned outside candidate control.
"""
import argparse
import hashlib
import json
import subprocess
import re
import run as runner
from pathlib import Path

HERE=Path(__file__).resolve().parent

def canonical(value):return json.dumps(value,sort_keys=True,separators=(',',':')).encode()
def digest(path):return hashlib.sha256(Path(path).read_bytes()).hexdigest()

def configure(settings, destination):
    required={'public_key','key_file','state','mirror','socket','builder_socket','builder_uid',
              'nixpkgs','guard','attestor','charon','source_guard','lean','proof_packages',
              'storage_obligations','mail_obligations','storage_models','mail_models','proof_manifest','reviewed_source','manifest_tool','boxes','system'}
    if set(settings)!=required: raise ValueError('missing or unknown provisioning settings: '+str(set(settings)^required))
    public=bytes.fromhex(settings['public_key'])
    boxes=settings['boxes']
    if len(public)!=32 or not isinstance(boxes,list) or not boxes or len(set(boxes))!=len(boxes) or not all(isinstance(name,str) and re.fullmatch(r'[a-zA-Z0-9_-]+',name) for name in boxes):
        raise ValueError('authority public key and unique nonempty box inventory required')
    if not isinstance(settings['builder_uid'],int) or settings['builder_uid']<=0:
        raise ValueError('separate unprivileged evaluator UID required')
    destination.mkdir(parents=True,exist_ok=False)
    checks=[]
    for area in ('storage','mail'):
        extract='extract-'+area
        recipe=HERE/'recipes'/('extract-core.sh' if area=='storage' else 'extract-mail.sh')
        checks.append({'id':extract,'kind':'extraction','sources':['Cargo.toml',f'core/{area}/core/Cargo.toml',f'core/{area}/core/src',f'core/{area}/core/build.rs',
            '.cargo','core/.cargo',f'core/{area}/.cargo',f'core/{area}/core/.cargo','rust-toolchain','rust-toolchain.toml'],
            'tools':[settings['charon'],settings['source_guard']], 'recipe':str(recipe),'recipe_sha256':digest(recipe)})
        recipe=HERE/'recipes'/f'check-{area}-proofs.sh'
        checks.append({'id':area+'-proofs','kind':'proof','sources':[f'proofs/code/{"core" if area=="storage" else "mail"}-lean/{name}' for name in (("Core.lean","CoreProofs.lean","CoreProofs") if area=="storage" else ("Mail.lean","MailProofs.lean","MailProofs"))],
            'tools':[settings['lean']],'recipe':str(recipe),'recipe_sha256':digest(recipe),'dependencies':[extract],
            'store_inputs':{'proofPackages':settings['proof_packages'],'obligations':settings[area+'_obligations'],'proofManifest':settings['proof_manifest'],'externalModels':settings[area+'_models']}})
    recipe=HERE/'recipes/import-artifacts.sh'
    expression=HERE/'build-os.nix'
    artifacts=['os/'+name for name in sorted(settings['boxes'])]
    checks.append({'id':'os-build','kind':'artifact','sources':['@repository'],'tools':[],
                   'recipe':str(recipe),'recipe_sha256':digest(recipe),'build_plan':'os',
                   'build_expression_sha256':digest(expression),'artifact_ids':artifacts})
    recipe=HERE/'recipes/validate-artifacts.sh'
    checks.append({'id':'storage-retention-vm','kind':'runtime','sources':[],'tools':[],
                   'recipe':str(recipe),'recipe_sha256':digest(recipe),'dependencies':['os-build'],
                   'validation_driver':'storage-retention'})
    recipe=HERE/'recipes/validate-command.sh'
    checks.append({'id':'storage-runtime','kind':'runtime','sources':[],'tools':[],
                   'recipe':str(recipe),'recipe_sha256':digest(recipe),'dependencies':['os-build'],
                   'validation_driver':'storage-runtime'})
    portable={'version' :1,'public_key':list(public),'engine_revision':subprocess.check_output([settings['attestor'],'engine-revision'],text=True).strip(),
              'required_checks':[c['id'] for c in checks],'artifact_check':'os-build','artifact_consumers':['storage-retention-vm','storage-runtime']}
    specifications={name:digest(Path(settings['reviewed_source'])/name) for name in runner.SPECIFICATIONS}
    runner_policy={'schema':1,'nixpkgs':settings['nixpkgs'],'guard':settings['guard'],'attestor':settings['attestor'],
            'state':settings['state'],'key_file':settings['key_file'],'public_key':settings['public_key'],
            'specifications':specifications,'oracles':runner.oracle_sources(Path(settings['reviewed_source'])),'canary_directory':'/tmp/commonty-ci-authority-canary','canary_port':41737,'checks':checks,
            'builder':{'socket':settings['builder_socket'],'uid':settings['builder_uid']}}
    authority={'runner_policy':str(destination/'runner.json'),'validation_policy':str(destination/'validation-policy.json'),
               'mirror':settings['mirror'],'socket':settings['socket']}
    plan={'expression':str(expression),'sha256':digest(expression),'public_policy':str(destination/'validation-policy.json'),
          'artifact_ids':artifacts,'manifest_tool':settings['manifest_tool']+'/bin/commonty',
          'parameters':{'nixpkgs':settings['nixpkgs'],'system':settings['system'],'boxes':settings['boxes'],
                        'reviewedSource':settings['reviewed_source'],'manifestTool':settings['manifest_tool']}}
    for name,value in [('runner',runner_policy),('validation-policy',portable),('authority',authority),('os-build-plan',plan)]:
        (destination/(name+'.json')).write_bytes(canonical(value)+b'\n')
    return portable

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('settings',type=Path);parser.add_argument('destination',type=Path)
    args=parser.parse_args();configure(json.loads(args.settings.read_text()),args.destination.resolve())
