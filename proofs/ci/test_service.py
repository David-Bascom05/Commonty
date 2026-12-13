import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

spec=importlib.util.spec_from_file_location('service',Path(__file__).with_name('service.py'))
service=importlib.util.module_from_spec(spec);spec.loader.exec_module(service)

class ServiceTests(unittest.TestCase):
    def test_request_cannot_override_authority(self):
        for value in ({'revision':'a'*40,'policy':{}},{'revision':'a'*40,'artifacts':{}},[],{}):
            with self.assertRaises(ValueError): service.validate_request(value)

    def test_production_service_cannot_omit_reviewed_specification_pins(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            (root/'runner.json').write_text(json.dumps({'checks':[{'id':'proof'}]}))
            (root/'portable.json').write_text(json.dumps({'required_checks':['proof']}))
            with self.assertRaisesRegex(ValueError,'specification inventory'):
                service.execute({'runner_policy':str(root/'runner.json'),'validation_policy':str(root/'portable.json')},{'revision':'a'*40})

    def test_production_service_requires_runtime_oracle_pins(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            (root/'runner.json').write_text(json.dumps({'specifications':{name:'a'*64 for name in service.runner.SPECIFICATIONS},'checks':[]}))
            (root/'portable.json').write_text('{}')
            with self.assertRaisesRegex(ValueError,'oracle pins'):
                service.execute({'runner_policy':str(root/'runner.json'),'validation_policy':str(root/'portable.json')},{'revision':'a'*40})

    def test_export_is_exact_revision_and_rejects_symlinks(self):
        with tempfile.TemporaryDirectory() as root:
            root=Path(root);repo=root/'repo';repo.mkdir()
            def git(*args):
                return subprocess.check_output(['git','-C',str(repo),*args],stderr=subprocess.DEVNULL,text=True).strip()
            git('init');git('config','user.email','fixture@example.invalid');git('config','user.name','Fixture')
            (repo/'input').write_text('committed');git('add','.');git('commit','-m','fixture')
            rev=git('rev-parse','HEAD');(repo/'input').write_text('uncommitted')
            out=root/'out';out.mkdir();service.export_revision(repo/'.git',rev,out)
            self.assertEqual((out/'input').read_text(),'committed')
            with self.assertRaises(ValueError):service.export_revision(repo/'.git','HEAD',out)
            (repo/'escape').symlink_to('/etc/passwd');git('add','escape');git('commit','-m','symlink')
            with self.assertRaises(ValueError):service.export_revision(repo/'.git',git('rev-parse','HEAD'),out)

if __name__=='__main__':unittest.main()
