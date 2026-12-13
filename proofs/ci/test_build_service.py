import importlib.util
import json
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import patch

spec=importlib.util.spec_from_file_location('builder',Path(__file__).with_name('build_service.py'))
builder=importlib.util.module_from_spec(spec);spec.loader.exec_module(builder)

class BuildServiceTests(unittest.TestCase):
    def test_requests_cannot_select_expressions_or_artifact_claims(self):
        for request in ({'source':'/tmp/checkout','revision':'a'*40,'plan':'os'},
                        {'source':'/nix/store/'+'a'*32+'-source/../secret','revision':'a'*40,'plan':'os'},
                        {'source':'/nix/store/'+'a'*32+'-source','revision':'a'*40,'plan':'os','expression':'evil'}):
            with self.assertRaises(ValueError):builder.validate_request(request,{'plans':{'os':{}}})

    def test_reviewed_expression_identity_checked_before_execution(self):
        with tempfile.TemporaryDirectory() as root:
            expression=Path(root)/'build.nix';expression.write_text('candidate expression')
            config={'work':root,'plans':{'os':{'expression':str(expression),'sha256':'0'*64}}}
            request={'source':'/nix/store/'+'a'*32+'-source','revision':'a'*40,'plan':'os'}
            with patch.object(Path,'is_dir',return_value=True):
                with self.assertRaisesRegex(ValueError,'expression changed'):builder.build(config,request)

    def test_peer_identity_is_verified_before_sending_source(self):
        with tempfile.TemporaryDirectory() as root:
            endpoint=str(Path(root)/'socket')
            with socket.socket(socket.AF_UNIX) as server:
                server.bind(endpoint);server.listen()
                with self.assertRaisesRegex(ValueError,'service identity'):
                    builder.request(endpoint,{},-1)

if __name__=='__main__':unittest.main()
