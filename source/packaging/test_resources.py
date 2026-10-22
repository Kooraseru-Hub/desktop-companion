"""Resource staging acceptance: invalid declarations preserve the previous baseline."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from resources import stage


class ResourceStaging(unittest.TestCase):
    def test_declared_payload_and_failed_replacements(self):
        cases = json.loads((Path(__file__).parent / 'tests/resource-cases.json').read_text())
        with tempfile.TemporaryDirectory(prefix='companion-packaging-') as temporary:
            root = Path(temporary)
            (root / 'source').mkdir()
            (root / 'assets/nested').mkdir(parents=True)
            payload = root / 'assets/idle.vrma'
            payload.write_bytes(b'baseline fixture')
            declaration = root / 'source/build.toml'
            declaration.write_text('[resources]\nfiles=["assets/idle.vrma"]\n[resources.defaults]\nidle="assets/idle.vrma"\n')
            output = root / 'distribution/resources'
            stage(root, output)
            expected = (output / 'manifest.json').read_bytes()
            manifest = json.loads(expected)
            self.assertEqual(manifest['defaults']['idle'], 'idle.vrma')
            self.assertEqual(manifest['files']['idle.vrma']['sha256'], hashlib.sha256(payload.read_bytes()).hexdigest())
            for case in cases:
                with self.subTest(case=case['name']):
                    defaults = '\n'.join(f'{key}={json.dumps(value)}' for key, value in case['defaults'].items())
                    declaration.write_text(f'[resources]\nfiles={json.dumps(case["files"])}\n[resources.defaults]\n{defaults}\n')
                    with self.assertRaises((ValueError, FileNotFoundError)):
                        stage(root, output)
                    self.assertEqual((output / 'manifest.json').read_bytes(), expected)
                    self.assertEqual((output / 'idle.vrma').read_bytes(), payload.read_bytes())


if __name__ == '__main__':
    unittest.main()
