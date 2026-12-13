import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

spec=importlib.util.spec_from_file_location('configure',Path(__file__).with_name('configure.py'))
configure=importlib.util.module_from_spec(spec);spec.loader.exec_module(configure)

class ConfigureTests(unittest.TestCase):
    def test_generated_policy_requires_both_proofs_and_actual_runtime_consumers(self):
        keys=('key_file state mirror socket builder_socket nixpkgs guard attestor charon source_guard lean '
              'proof_packages storage_obligations mail_obligations storage_models mail_models proof_manifest '
              'reviewed_source manifest_tool').split()
        settings={key:'/installed/'+key for key in keys}
        settings.update(public_key='11'*32,builder_uid=493,boxes=['fixture'],system='x86_64-linux')
        with tempfile.TemporaryDirectory() as root:
            destination=Path(root)/'policy'
            reviewed=Path(root)/'reviewed';settings['reviewed_source']=str(reviewed)
            for name in configure.runner.SPECIFICATIONS:
                file=reviewed/name;file.parent.mkdir(parents=True,exist_ok=True);file.write_text('reviewed spec')
            (reviewed/'.github/storage/requirements.json').write_text(json.dumps({'requirements':[{'implementation_checks':[{'path':'oracle.rs'}]}]}))
            (reviewed/'oracle.rs').write_text('reviewed oracle')
            with patch.object(configure.subprocess,'check_output',return_value='installed-engine\n'):
                policy=configure.configure(settings,destination)
            self.assertEqual(policy['engine_revision'],'installed-engine')
            self.assertEqual(set(policy['required_checks']),{'extract-storage','storage-proofs','extract-mail','mail-proofs','os-build','storage-retention-vm','storage-runtime'})
            self.assertEqual(set(policy['artifact_consumers']),{'storage-retention-vm','storage-runtime'})
            runner=json.loads((destination/'runner.json').read_text())
            self.assertEqual(runner['oracles'],{'oracle.rs':configure.digest(reviewed/'oracle.rs')})
            self.assertEqual(runner['checks'][4]['sources'],['@repository'])
            self.assertEqual(runner['checks'][1]['store_inputs']['externalModels'],'/installed/storage_models')
            self.assertFalse((destination/'key').exists())

if __name__=='__main__':unittest.main()
