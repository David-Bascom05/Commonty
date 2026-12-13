#!/usr/bin/env python3
"""Trusted dispatcher: construct a sandbox from exact immutable input trees.

Install this program and its policy independently of candidate source. Never
execute a candidate's workflow or Nix expression on the signing host. The only
candidate execution is the fixed recipe inside a no-network Nix sandbox.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import stat
import fcntl
import subprocess
import tempfile
import build_service


OPTIONS = []  # Each trusted recipe enforces isolation before candidate code runs.
SPECIFICATIONS = (
    'docs/design/storage.md', 'docs/design/storage-retention-protocol.md',
    'docs/design/accounts.md', 'docs/design/email.md', 'docs/design/repository-ci.md',
    '.github/storage/requirements.json',
)


def verify_specifications(source, policy):
    for name, expected in policy.get('specifications', {}).items():
        path = Path(name)
        if path.is_absolute() or '..' in path.parts:
            raise ValueError('specification path must stay inside the candidate')
        file = source / path
        if not file.is_file() or sha(file.read_bytes()) != expected:
            raise ValueError(f'specification differs from installed reviewed policy: {name}')


ORACLE_TREES = ('core/storage/store/tests','core/storage/net/tests','core/network/tests','core/transport/tests','core/accounts/keys/tests','core/git/remote/tests/fixtures','tests/storage')

def oracle_sources(source):
    catalogue=json.loads((source/'.github/storage/requirements.json').read_text())
    names={item['path'] for row in catalogue['requirements'] for item in row['implementation_checks']}
    for directory in ORACLE_TREES:
        for path in (source/directory).rglob('*'):
            if path.is_file() and '__pycache__' not in path.parts:
                names.add(str(path.relative_to(source)))
    result={}
    for name in sorted(names):
        path=Path(name)
        if path.is_absolute() or '..' in path.parts or (source/path).is_symlink():
            raise ValueError('invalid required oracle source path')
        result[name]=sha((source/path).read_bytes())
    return result

def verify_oracles(source,policy):
    if 'oracles' not in policy:return
    actual=oracle_sources(source)
    if not actual or actual!=policy['oracles']:
        changed=sorted(name for name in set(actual)|set(policy['oracles']) if actual.get(name)!=policy['oracles'].get(name))
        raise ValueError('required test oracle differs from installed reviewed policy: '+', '.join(changed))


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(args, **kwargs):
    result = subprocess.run(args, capture_output=True, **kwargs)
    stderr = result.stderr.decode() if isinstance(result.stderr, bytes) else result.stderr
    if "ignoring the client-specified setting" in stderr or "disabling sandbox" in stderr:
        raise RuntimeError(f"requested isolation was not enforced: {stderr}")
    if result.returncode:
        raise RuntimeError(f"command failed ({result.returncode}): {args}\n{stderr}")
    return result.stdout


def nix_string(text):
    return json.dumps(str(text), ensure_ascii=False).replace("${", r"\${")


def store_path(path):
    path = str(path)
    if not path.startswith("/nix/store/") or "/" in path[11:] or not Path(path).exists():
        raise ValueError(f"not an existing immutable store root: {path}")
    return path


def add(path):
    return run(["nix-store", "--add", str(path)], text=True).strip()


def snapshot(source, scope, destination):
    """Copy only the input universe visible to this recipe, including absences.

    Missing selected paths remain absent and are keyed by the scope. We do not
    infer dependencies from a previous execution or a changed-file heuristic.
    """
    source = source.resolve()
    if scope == ["@repository"]:
        scope = sorted(p.name for p in source.iterdir())
    for item in scope:
        path = Path(item)
        if path.is_absolute() or ".." in path.parts or item in ("", "."):
            raise ValueError("source scopes must be explicit repository-relative paths")
        origin, target = source / path, destination / path
        if not origin.exists() and not origin.is_symlink():
            continue
        if origin.is_symlink() or any(p.is_symlink() for p in origin.parents if p != source and source in p.parents):
            raise ValueError(f"symlinked source root: {item}")
        target.parent.mkdir(parents=True, exist_ok=True)
        if origin.is_dir():
            for child in origin.rglob("*"):
                if child.is_symlink():
                    raise ValueError(f"symlinked input: {child.relative_to(source)}")
            shutil.copytree(origin, target, dirs_exist_ok=True)
        else:
            shutil.copy2(origin, target)


def check_policy(policy, check):
    # Unrelated obligations belong to aggregate policy, not this check's input
    # universe. Every value used to instantiate this check is included here.
    common = {key:policy[key] for key in ('schema','nixpkgs','guard','attestor','public_key',
                                       'canary_directory','canary_port')}
    common['specifications'] = policy.get('specifications', {})
    if check['kind'] in ('runtime','artifact'):common['oracles']=policy.get('oracles',{})
    if 'build_plan' in check:
        common['builder'] = policy['builder']
    return {'execution':common,'check':check}


def canonical_extraction(output, check_id, work):
    source = Path(output)
    if any(path.is_symlink() for path in source.rglob('*')):
        raise ValueError('extracted model cannot contain symlinks')
    target = work / ('model-' + check_id)
    shutil.copytree(source,target)
    return add(target)


def instantiate(policy, check, source, recipe, dependency_outputs):
    pkgs = store_path(policy["nixpkgs"])
    tools = [store_path(p) for p in check["tools"]]
    extra = check.get("store_inputs", {})
    if any(name not in ("proofPackages", "obligations", "cargoVendor", "artifactBundle", "validationDriver", "proofManifest", "externalModels") for name in extra):
        raise ValueError("unsupported additional sandbox input")
    extra_attributes = "\n".join(name + " = builtins.storePath " + nix_string(store_path(value)) + ";" for name,value in extra.items())
    # Only this trusted expression is evaluated on the host. No candidate .nix
    # is imported, so Nix evaluation cannot read the signer's private files.
    sentinel = policy["canary_directory"] + "/sentinel"
    canary = ("import pathlib,socket; "
        + f"assert not pathlib.Path({sentinel!r}).exists(), 'host filesystem leaked'; "
        + f"s=socket.socket(); s.settimeout(1); r=s.connect_ex(('127.0.0.1',{int(policy['canary_port'])})); assert r != 0, 'host network leaked'")
    expression = f'''let
      pkgs = import (builtins.storePath {nix_string(pkgs)}) {{}};
      source = builtins.storePath {nix_string(source)};
      recipe = builtins.storePath {nix_string(recipe)};
      tools = [ {' '.join('(builtins.storePath '+nix_string(t)+')' for t in tools)} ];
    in pkgs.runCommand {nix_string('commonty-ci-'+check['id'])} {{
      nativeBuildInputs = [ pkgs.bash pkgs.coreutils pkgs.python3 ] ++ tools;
      inherit source recipe;
      {extra_attributes}
      policyIdentity = {nix_string(sha(canonical(check_policy(policy, check))))};
      dependencyOutputs = [ {' '.join('(builtins.storePath '+nix_string(t)+')' for t in dependency_outputs)} ];
      allowSubstitutes = false;
      preferLocalBuild = true;
      __noChroot = false;
    }} ''
      python3 -I -c {nix_string(canary)}
      mkdir work home
      cp -R "$source"/. work/
      chmod -R u+w work
      export HOME="$TMPDIR/home"
      export LC_ALL=C
      export TZ=UTC
      cd work
      bash "$recipe"
    ''
    '''
    drv = run(["nix-instantiate", "--expr", expression, *OPTIONS], text=True).strip()
    descriptions = json.loads(run(["nix", "derivation", "show", drv], text=True))
    descriptions = descriptions.get("derivations", descriptions)
    description = descriptions.get(drv, descriptions.get(Path(drv).name))
    if description is None:
        raise ValueError("derivation response does not identify the requested check")
    environment = description["env"]
    if environment.get("__noChroot", "") not in ("", "0") or any(environment.get(k) for k in ("outputHash", "__impure", "impureEnvVars")):
        raise ValueError("check derivation requested an isolation bypass")
    output = description["outputs"]["out"]["path"]
    if not output.startswith("/"):
        output = "/nix/store/" + output
    # Realize tools before recording a check attempt. Their acquisition is
    # infrastructure, not a pass/fail result for the candidate's obligation.
    realized = []
    input_drvs = description.get("inputDrvs")
    if input_drvs is None:
        input_drvs = {}
        for name, edge in description["inputs"]["drvs"].items():
            if edge["dynamicOutputs"]:
                raise ValueError("dynamic derivation dependencies are unsupported")
            input_drvs["/nix/store/" + name] = edge["outputs"]
    for dependency, outputs in input_drvs.items():
        for out in outputs:
            realized.extend(run(["nix", "build", "--no-link", "--print-out-paths", f"{dependency}^{out}", *OPTIONS], text=True).splitlines())
    return drv, output, sorted(set(realized))


def closure(roots):
    roots = sorted(set(roots))
    data = json.loads(run(["nix", "path-info", "--recursive", "--json", *roots], text=True))
    nodes = []
    for path, item in sorted(data.items()):
        if not item.get("narHash"):
            raise ValueError(f"unhashed store input: {path}")
        nodes.append({"path": path, "narHash": item["narHash"], "references": sorted(item["references"])})
    return {"roots": roots, "nodes": nodes}


def isolation_environment(policy):
    config = json.loads(run(["nix", "config", "show", "--json"], text=True))
    value = lambda key: config[key]["value"]
    if value("sandbox") not in (True, "true"):
        raise ValueError("trusted daemon must enable sandboxing")
    mounts = value("sandbox-paths")
    if isinstance(mounts, dict):
        mounts = [f"{target}={entry['source']}" for target, entry in mounts.items()]
    if isinstance(mounts, str):
        mounts = mounts.split()
    roots = []
    for mount in mounts:
        if not mount.startswith("/bin/sh=/nix/store/"):
            raise ValueError(f"undeclared host bind mount: {mount}")
        roots.append("/".join(mount.split("=", 1)[1].split("/")[:4]))
    directory = Path(policy["canary_directory"])
    if directory.parent != Path("/tmp"):
        raise ValueError("canary directory must be directly under /tmp")
    directory.mkdir(mode=0o755, exist_ok=True)
    meta = directory.lstat()
    if not stat.S_ISDIR(meta.st_mode) or meta.st_uid != os.getuid():
        raise ValueError("canary directory is not owned by this runner")
    directory.chmod(0o755)
    sentinel = directory / "sentinel"
    if sentinel.exists() or sentinel.is_symlink():
        meta = sentinel.lstat()
        if not stat.S_ISREG(meta.st_mode) or meta.st_uid != os.getuid():
            raise ValueError("unsafe canary sentinel")
    sentinel.write_text("host-only isolation sentinel\n")
    sentinel.chmod(0o644)
    listener = socket.socket()
    listener.bind(("127.0.0.1", policy["canary_port"]))
    listener.listen()
    identity = {"mode":"in-recipe-v1", "sandbox":value("sandbox"),
                "sandbox_paths":sorted(mounts), "sentinel":str(sentinel), "port":policy["canary_port"]}
    return listener, identity, roots


def dispatch_unlocked(source, policy_path, selected=None, verified_revision=None):
    policy = json.loads(policy_path.read_text())
    if policy["schema"] != 1:
        raise ValueError("unsupported trusted runner policy")
    verify_specifications(source, policy)
    verify_oracles(source, policy)
    checks = policy["checks"]
    ids = [check["id"] for check in checks]
    if len(set(ids)) != len(ids):
        raise ValueError("duplicate check IDs")
    if selected and selected not in ids:
        raise ValueError("unknown check")
    # The configured policy, guard and attestor are installed host authority,
    # not candidate files. Their identities are included in every input key.
    guard, attestor = Path(policy["guard"]), Path(policy["attestor"])
    runner = sha(canonical({"dispatcher": sha(Path(__file__).read_bytes()),
                            "guard": sha(guard.read_bytes()), "attestor": sha(attestor.read_bytes()),
                            "build_service": sha(Path(build_service.__file__).read_bytes())}))
    outcomes, outputs = {}, {}
    with tempfile.TemporaryDirectory(prefix="commonty-ci-") as temporary:
        work = Path(temporary)
        listener, isolation, sandbox_roots = isolation_environment(policy)
        # Keep the listener alive until all check processes have exited.
        # Concurrent dispatches are serialized by the trusted service.
        with listener:
            for check in checks:
                if selected and check["id"] != selected:
                    continue
                if check["kind"] not in ("proof", "extraction", "runtime", "artifact"):
                    raise ValueError("unknown cache eligibility class")
                dependencies = check.get("dependencies", [])
                if any(dependency not in outputs for dependency in dependencies):
                    raise ValueError("dependency results are missing or out of order")
                target = work / check["id"]
                target.mkdir()
                snapshot(source, check["sources"], target)
                stored_source = add(target)
                recipe_file = Path(check["recipe"])
                if sha(recipe_file.read_bytes()) != check["recipe_sha256"]:
                    raise ValueError("trusted recipe identity changed")
                stored_recipe = add(recipe_file)
                execution_check = dict(check)
                build_result = None
                if "build_plan" in check:
                    if check["kind"] != "artifact" or verified_revision is None:
                        raise ValueError("isolated build requires an artifact check and verified revision")
                    builder = policy["builder"]
                    producer_plan = work / (check["id"] + "-producer.json")
                    producer_plan.write_bytes(canonical({"schema":1,"check":check["id"],"source":stored_source,
                        "revision":verified_revision,"policy":sha(canonical(check_policy(policy,check))),"runner":runner}))
                    attempt = run([str(attestor),"producer-start",str(producer_plan),policy["key_file"],policy["state"]],text=True).strip()
                    completion = work / (check["id"] + "-completion.json")
                    try:
                        build_result = build_service.request(builder["socket"],
                            {"source":stored_source,"revision":verified_revision,"plan":check["build_plan"]}, builder["uid"])
                        if build_result["expression_sha256"] != check["build_expression_sha256"]:
                            raise ValueError("build service used a different reviewed expression")
                    except Exception as error:
                        completion.write_bytes(canonical({"success":False,"detail":str(error)}))
                        run([str(attestor),"producer-finish",str(producer_plan),policy["key_file"],policy["state"],attempt,str(completion)],text=True)
                        raise
                    completion.write_bytes(canonical({"success":True,"detail":build_result}))
                    run([str(attestor),"producer-finish",str(producer_plan),policy["key_file"],policy["state"],attempt,str(completion)],text=True)
                    execution_check["store_inputs"] = dict(check.get("store_inputs", {}), artifactBundle=store_path(build_result["bundle"]))
                if "validation_driver" in check:
                    if check["kind"] != "runtime" or len(dependencies) != 1:
                        raise ValueError("artifact driver needs exactly one producer dependency")
                    driver = Path(outputs[dependencies[0]]) / "validators" / check["validation_driver"]
                    execution_check["store_inputs"] = dict(check.get("store_inputs", {}), validationDriver=store_path(str(driver.resolve(strict=True))))
                drv, output, realized = instantiate(policy, execution_check, stored_source, stored_recipe, [outputs[d] for d in dependencies])
                graph = closure([drv, stored_source, stored_recipe, *realized, *sandbox_roots, *(outputs[d] for d in dependencies)])
                graph_path = work / "closure.json"
                graph_path.write_bytes(canonical(graph))
                run([str(guard), str(graph_path)], text=True)
                plan = {"schema": 1, "check": check["id"], "kind": check["kind"], "derivation": drv,
                        "output": output, "policy": sha(canonical(check_policy(policy, check))), "runner": runner,
                        "inputs": {"scope": check["sources"], "closure": graph, "isolation": isolation,
                                   "dependencies": {d:({"output":outputs[d]} if check["kind"] == "proof" else outcomes[d]) for d in dependencies}}}
                if build_result is not None:
                    plan["inputs"]["isolated_build"] = build_result
                if check["kind"] == "artifact":
                    if verified_revision is None:
                        raise ValueError("artifact production requires a revision verified by the trusted source service")
                    plan["inputs"]["revision"] = verified_revision
                    plan["inputs"]["artifact_ids"] = check["artifact_ids"]
                plan_path = work / "plan.json"
                plan_path.write_bytes(canonical(plan))
                evidence = run([str(attestor), "run", str(plan_path), policy["key_file"], policy["state"]], text=True).strip()
                # Consume verified evidence, not just the runner process's exit code.
                report = json.loads(run([str(attestor), "verify", evidence, policy["public_key"], sha(canonical(plan)), check["id"]], text=True))
                outcomes[check["id"]] = {"input_digest": report["input_digest"], "artifacts": report["artifacts"], "evidence": evidence}
                outputs[check["id"]] = canonical_extraction(output,check["id"],work) if check["kind"] == "extraction" else output
    return outcomes


def dispatch(source, policy_path, selected=None, verified_revision=None):
    policy = json.loads(policy_path.read_text())
    state = Path(policy["state"])
    state.mkdir(parents=True, exist_ok=True)
    with (state / "dispatcher.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return dispatch_unlocked(source, policy_path, selected, verified_revision)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--policy", type=Path, required=True)
    parser.add_argument("--check")
    args = parser.parse_args()
    print(json.dumps(dispatch(args.source, args.policy, args.check), indent=2))
