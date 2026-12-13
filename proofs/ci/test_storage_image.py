import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

spec=importlib.util.spec_from_file_location('storage_image',Path(__file__).with_name('check-storage-image.py'))
image=importlib.util.module_from_spec(spec);spec.loader.exec_module(image)

class ImageTests(unittest.TestCase):
    def fixture(self,root):
        units=root/'etc/systemd/system';units.mkdir(parents=True)
        cfg=root/'etc/commonty-storage/box.json';cfg.parent.mkdir()
        cfg.write_text(json.dumps({'data':'/data/storage','disks':[], 'retention_socket':'/run/retention.sock','retention_custodian_socket':'/run/custodian.sock'}))
        common=f'[Service]\nEnvironment="COMMONTY_STORAGE_BOX_CONFIG={cfg}"\nNoNewPrivileges=true\n'
        restricted='ProtectSystem=strict\nProtectHome=true\nPrivateTmp=true\nPrivateDevices=true\nRestrictNamespaces=true\nProtectKernelModules=true\nProtectKernelTunables=true\nCapabilityBoundingSet=\n'
        (units/'commonty-storage.service').write_text(common+restricted+'User=commonty-storage\nExecStart=/storage/bin/commonty-storage-box serve\nInaccessiblePaths=/data/storage\nReadWritePaths=/data/state\n')
        (units/'commonty-retention.service').write_text(common+restricted+'User=commonty-retention\nExecStart=/storage/bin/commonty-retention serve\nInaccessiblePaths=-/data/storage/.zfs -/data/.zfs -/.zfs\n')
        (units/'commonty-retention-custodian.service').write_text(common+'User=root\nExecStart=/storage/bin/commonty-retention custodian\nStateDirectory=commonty-retention-custodian\nStateDirectoryMode=0700\nGroup=commonty-retention\n')
        return units

    def test_candidate_unit_cannot_weaken_tested_boundary(self):
        mutations=[('User=commonty-storage','User=root'),
            ('/storage/bin/commonty-storage-box','/different/bin/commonty-storage-box'),
            ('CapabilityBoundingSet=','CapabilityBoundingSet=CAP_SYS_ADMIN'),
            ('InaccessiblePaths=/data/storage','InaccessiblePaths=/elsewhere'),
            ('ReadWritePaths=/data/state','ReadWritePaths=/data/storage'),
            ('NoNewPrivileges=true','NoNewPrivileges=false')]
        for old,new in mutations:
            with self.subTest(mutation=old),tempfile.TemporaryDirectory() as directory:
                root=Path(directory);units=self.fixture(root);image.check(root,Path('/storage'))
                ordinary=units/'commonty-storage.service';ordinary.write_text(ordinary.read_text().replace(old,new))
                with self.assertRaises(ValueError):image.check(root,Path('/storage'))

    def test_override_and_missing_custodian_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);units=self.fixture(root)
            for name in ['commonty-storage.service.d','commonty-.service.d','service.d']:
                (units/name).mkdir()
                with self.assertRaisesRegex(ValueError,'drop-ins'):image.check(root,Path('/storage'))
                (units/name).rmdir()
            (units/'commonty-retention-custodian.service').unlink()
            with self.assertRaisesRegex(ValueError,'absent'):image.check(root,Path('/storage'))

if __name__=='__main__':unittest.main()
