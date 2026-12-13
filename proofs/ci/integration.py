#!/usr/bin/env python3
"""Exercise actual Nix isolation, signed result reuse and sticky failure state.

Uses an explicitly temporary RFC 8032 test identity. Nothing here authorizes a
production release or installs a production signing key.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import tempfile

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("ci_runner", HERE / "run.py")
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nixpkgs", required=True)
    parser.add_argument("--attestor", required=True)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ci-integration-") as temporary:
        root = Path(temporary)
        source = root / "candidate"
        source.mkdir()
        (source / "input").write_text("accepted")
        (source / "spec.md").write_text("reviewed requirement")
        (source / "unrelated").write_text("outside this restricted recipe's source universe")
        key = root / "test-key"
        key.write_text("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        key.chmod(0o600)
        recipe = root / "recipe.sh"
        recipe.write_text('set -eu\ntest ! -e unrelated\ntest "$(cat input)" = accepted\ncp input "$out"\n')
        policy = {"schema":1,"nixpkgs":args.nixpkgs,"guard":str(HERE / ".lake/build/bin/closure-guard"),
                  "attestor":str(Path(args.attestor).resolve()),"state":str(root / "state"),"key_file":str(key),
                  "public_key":"d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                  "canary_directory":f"/tmp/commonty-ci-canary-{os.getuid()}","canary_port":41737,
                  "specifications":{"spec.md":runner.sha((source/"spec.md").read_bytes())},
                  "checks":[{"id":"isolation-and-cache","kind":"proof","sources":["input"],"tools":[],
                             "recipe":str(recipe),"recipe_sha256":runner.sha(recipe.read_bytes())}]}
        policy_path = root / "policy.json"
        policy_path.write_bytes(runner.canonical(policy))
        # Construction is outside the recipe sandbox; its launch must still
        # enter authenticated history before contacting the evaluator.
        for interrupted in (False,True):
            producer=root/'producer.json'
            producer.write_bytes(runner.canonical({'schema':1,'check':'fixture-build-'+str(interrupted).lower(),
                'source':runner.add(source),'revision':'a'*40,'policy':'b'*64,'runner':'c'*64}))
            command=[args.attestor,'producer-start',str(producer),str(key),str(root/'producer-state')]
            attempt=runner.run(command,text=True).strip()
            if not interrupted:
                completion=root/'completion.json'
                completion.write_bytes(runner.canonical({'success':False,'detail':'candidate construction failed'}))
                runner.run([args.attestor,'producer-finish',str(producer),str(key),str(root/'producer-state'),attempt,str(completion)],text=True)
            try:runner.run(command,text=True)
            except RuntimeError as error:
                assert ('interrupted' if interrupted else 'prior failure') in str(error)
            else:raise AssertionError('external producer failure/interruption was retried')
        print('PASS: external construction failures and interruptions remain signed and blocking')
        first = runner.dispatch(source,policy_path)
        second = runner.dispatch(source,policy_path)
        assert first == second, "identical complete inputs did not reuse authenticated evidence"
        (source / "unrelated").write_text("changed but never mounted")
        assert runner.dispatch(source,policy_path) == first, "unmounted input changed the obligation"
        records = list(Path(first["isolation-and-cache"]["evidence"]).parent.glob("*.json"))
        assert len(records) == 2, "cached acceptance unexpectedly executed again"
        print("PASS: actual sandbox hides undeclared file and host network; signed proof result reused")
        changed_policy=dict(policy)
        changed_policy['checks']=policy['checks']+[dict(policy['checks'][0],id='unrelated-obligation')]
        policy_path.write_bytes(runner.canonical(changed_policy))
        assert runner.dispatch(source,policy_path,selected='isolation-and-cache')==first
        policy_path.write_bytes(runner.canonical(policy))
        print('PASS: changing an unrelated installed check does not invalidate this obligation')
        (source/'spec.md').write_text('silently weakened requirement')
        try:runner.dispatch(source,policy_path)
        except ValueError as error:assert 'specification differs' in str(error)
        else:raise AssertionError('candidate weakened its installed specification')
        (source/'spec.md').write_text('reviewed requirement')
        assert runner.dispatch(source,policy_path)==first
        print('PASS: candidate specification changes require installed policy review')

        model_recipe=root/'extract-model.sh'
        model_recipe.write_text('set -eu\nmkdir "$out"\ncp input "$out/model"\n')
        proof_recipe=root/'prove-model.sh'
        proof_recipe.write_text('set -eu\nread -r model <<< "$dependencyOutputs"\ntest "$(cat "$model/model")" = accepted\nprintf proof > "$out"\n')
        model_policy=dict(policy)
        model_policy['state']=str(root/'model-state')
        model_policy['checks']=[
            {'id':'extract-model','kind':'extraction','sources':['input'],'tools':[],
             'recipe':str(model_recipe),'recipe_sha256':runner.sha(model_recipe.read_bytes())},
            {'id':'prove-model','kind':'proof','sources':[],'tools':[],
             'recipe':str(proof_recipe),'recipe_sha256':runner.sha(proof_recipe.read_bytes()),'dependencies':['extract-model']}]
        model_path=root/'model-policy.json';model_path.write_bytes(runner.canonical(model_policy))
        model_first=runner.dispatch(source,model_path)
        model_recipe.write_text(model_recipe.read_text()+'# reviewed extractor change, identical model output\n')
        model_policy['checks'][0]['recipe_sha256']=runner.sha(model_recipe.read_bytes())
        model_path.write_bytes(runner.canonical(model_policy))
        model_second=runner.dispatch(source,model_path)
        assert model_first['extract-model']!=model_second['extract-model']
        assert model_first['prove-model']==model_second['prove-model']
        print('PASS: changed extraction executes; identical complete model/proof inputs reuse the proof')

        # Build bytes inside the sandbox, then execute a separate runtime check
        # against that exact producer output. The caller cannot choose digests.
        producer = root / "produce.sh"
        producer.write_text("set -eu\nmkdir \"$out\"\ncp input \"$out/package\"\ncat > \"$out/artifacts.json\" <<'JSON'\n{\"app/0.1/linux-x86_64\":{\"path\":\"package\",\"encoding\":\"file\"}}\nJSON\n")
        consumer = root / "consume.sh"
        consumer.write_text('set -eu\nread -r build <<< "$dependencyOutputs"\ntest "$(cat "$build/package")" = accepted\nprintf passed > "$out"\n')
        artifact_policy = dict(policy)
        artifact_policy['state'] = str(root/'artifact-state')
        artifact_policy['checks'] = [
            {'id':'artifact-build','kind':'artifact','sources':['input'],'tools':[],
             'recipe':str(producer),'recipe_sha256':runner.sha(producer.read_bytes()),
             'artifact_ids':['app/0.1/linux-x86_64']},
            {'id':'artifact-runtime','kind':'runtime','sources':[],'tools':[],
             'recipe':str(consumer),'recipe_sha256':runner.sha(consumer.read_bytes()),
             'dependencies':['artifact-build']}]
        artifact_path=root/'artifact-policy.json'
        artifact_path.write_bytes(runner.canonical(artifact_policy))
        runs=runner.dispatch(source,artifact_path,verified_revision='a'*40)
        portable={'version':1,'public_key':list(bytes.fromhex(policy['public_key'])),
                  'engine_revision':'repository-ci-v1','required_checks':['artifact-build','artifact-runtime'],
                  'artifact_check':'artifact-build','artifact_consumers':['artifact-runtime']}
        # Use the actual report's installed engine identity.
        import base64
        report=json.loads(base64.b64decode(json.loads(Path(runs['artifact-build']['evidence']).read_text())['payload']))
        portable['engine_revision']=report['engine_revision']
        (root/'portable.json').write_bytes(runner.canonical(portable))
        plan=root/'artifact-state'/runs['artifact-build']['input_digest']/'plan'
        candidate=json.loads(runner.run([args.attestor,'candidate',str(plan)]))
        assert candidate['artifacts']=={'app/0.1/linux-x86_64':runner.sha(b'accepted')}
        (root/'candidate.json').write_bytes(runner.canonical(candidate))
        (root/'runs.json').write_bytes(runner.canonical(runs))
        def aggregate(destination):
            return runner.run([args.attestor,'aggregate',str(root/'portable.json'),str(root/'candidate.json'),
                               str(root/'runs.json'),str(key),str(root/'artifact-state'),str(destination)])
        aggregate(root/'bundle.json')
        candidate['artifacts']['app/0.1/linux-x86_64']='0'*64
        (root/'candidate.json').write_bytes(runner.canonical(candidate))
        try: aggregate(root/'forged-bundle.json')
        except RuntimeError as error: assert 'actual verified build output' in str(error)
        else: raise AssertionError('caller-selected artifact digest was signed')
        assert not (root/'forged-bundle.json').exists()
        again=runner.dispatch(source,artifact_path,verified_revision='a'*40)
        assert again['artifact-build']==runs['artifact-build']
        assert again['artifact-runtime']['evidence']!=runs['artifact-runtime']['evidence']
        print('PASS: exact built bytes bound to runtime evidence; caller forgery rejected; runtime executes again')

        (source / "input").write_text("rejected")
        for attempt in range(2):
            try:
                runner.dispatch(source,policy_path)
            except RuntimeError as error:
                assert "check failed" in str(error) if attempt == 0 else "prior failure blocks" in str(error)
            else:
                raise AssertionError("failed obligation was accepted")
        assert len(list((root / "state").rglob("*.json"))) == 4, "failure was retried instead of staying blocked"
        print("PASS: changed declared input executes; failed result remains blocking on repeat")

        (source / "input").write_text("accepted")
        evidence = Path(first["isolation-and-cache"]["evidence"])
        corrupted = json.loads(evidence.read_text())
        corrupted["signature"] = "AA=="
        evidence.write_text(json.dumps(corrupted))
        try:
            runner.dispatch(source,policy_path)
        except RuntimeError as error:
            assert "signature" in str(error)
        else:
            raise AssertionError("forged cached result was reused")
        print("PASS: forged evidence rejected")


if __name__ == "__main__": main()
