import importlib.util
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory


def load_intake_module():
    module_path = Path(__file__).resolve().parents[1] / "scripts" / "assets" / "intake_cc0_assets.py"
    spec = importlib.util.spec_from_file_location("intake_cc0_assets_for_tests", module_path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Unable to load {module_path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


class AssetIntakePathContainmentTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.intake = load_intake_module()

    def test_allows_missing_nested_child_under_existing_vault(self):
        with TemporaryDirectory() as temp_dir:
            vault = Path(temp_dir) / "vault"
            vault.mkdir()
            child = vault / "sources" / "kaykit" / "pack" / "mesh.fbx"

            self.intake.assert_under(vault, child)

    def test_allows_existing_child_under_vault(self):
        with TemporaryDirectory() as temp_dir:
            vault = Path(temp_dir) / "vault"
            child = vault / "sources" / "existing.bin"
            child.parent.mkdir(parents=True)
            child.write_bytes(b"asset")

            self.intake.assert_under(vault, child)

    def test_rejects_parent_traversal_outside_vault(self):
        with TemporaryDirectory() as temp_dir:
            vault = Path(temp_dir) / "vault"
            vault.mkdir()
            child = vault / "sources" / ".." / ".." / "outside.bin"

            with self.assertRaisesRegex(ValueError, "outside intended directory"):
                self.intake.assert_under(vault, child)

    def test_rejects_absolute_path_outside_vault(self):
        with TemporaryDirectory() as temp_dir:
            root = Path(temp_dir)
            vault = root / "vault"
            outside = root / "outside" / "asset.bin"
            vault.mkdir()

            with self.assertRaisesRegex(ValueError, "outside intended directory"):
                self.intake.assert_under(vault, outside)


if __name__ == "__main__":
    unittest.main()
