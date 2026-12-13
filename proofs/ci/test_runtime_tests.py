import importlib.util
from pathlib import Path
import unittest

spec=importlib.util.spec_from_file_location('runtime_tests',Path(__file__).with_name('check-runtime-tests.py'))
runtime=importlib.util.module_from_spec(spec);spec.loader.exec_module(runtime)

class RuntimeTests(unittest.TestCase):
    def test_disabling_or_ignoring_test_does_not_satisfy_reviewed_inventory(self):
        catalogue={'requirements':[{'implementation_checks':[{'id':'protects_data','path':'test.rs'}]}]}
        runtime.verify(catalogue,'test tests::protects_data ... ok\n')
        for output in ('test result: ok. 0 passed; 0 failed','test tests::protects_data ... ignored\n','test tests::another_test ... ok\n'):
            with self.subTest(output=output),self.assertRaisesRegex(ValueError,'did not execute'):
                runtime.verify(catalogue,output)

if __name__=='__main__':unittest.main()
