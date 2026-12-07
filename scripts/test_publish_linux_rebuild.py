import importlib.util
import json
import pathlib
import tempfile
import unittest

from release_targets import LINUX_TARGETS, WINDOWS_TARGET

SCRIPT = pathlib.Path(__file__).with_name("publish-linux-rebuild.py")

spec = importlib.util.spec_from_file_location("publish_linux_rebuild", SCRIPT)
publish_linux_rebuild = importlib.util.module_from_spec(spec)
spec.loader.exec_module(publish_linux_rebuild)


def build_info(directory: pathlib.Path, target: str) -> None:
    path = directory / f"build-info-{target}.json"
    path.write_text(json.dumps({"tag": "v1.2.3", "target": target, "sourceCommit": "abc"}))


class RebuiltBuilds(unittest.TestCase):
    def test_asks_for_one_rebuild_per_linux_target(self):
        with tempfile.TemporaryDirectory() as directory:
            for target in LINUX_TARGETS:
                build_info(pathlib.Path(directory), target)
            builds = publish_linux_rebuild.rebuilt_builds(pathlib.Path(directory))
        self.assertEqual(sorted(build["target"] for build in builds), sorted(LINUX_TARGETS))

    def test_refuses_a_missing_linux_architecture(self):
        with tempfile.TemporaryDirectory() as directory:
            build_info(pathlib.Path(directory), LINUX_TARGETS[0])
            with self.assertRaises(ValueError):
                publish_linux_rebuild.rebuilt_builds(pathlib.Path(directory))

    def test_refuses_a_target_that_is_not_linux(self):
        with tempfile.TemporaryDirectory() as directory:
            for target in LINUX_TARGETS:
                build_info(pathlib.Path(directory), target)
            build_info(pathlib.Path(directory), WINDOWS_TARGET)
            with self.assertRaises(ValueError):
                publish_linux_rebuild.rebuilt_builds(pathlib.Path(directory))


class RenamePlan(unittest.TestCase):
    def test_preserves_each_original_with_the_run_id(self):
        assets = [{"id": 1, "name": "SHA256SUMS"}, {"id": 2, "name": "git-twig.rb"}]
        plan = publish_linux_rebuild.rename_plan(assets, ["SHA256SUMS", "git-twig.rb"], "42")
        self.assertEqual(plan, [
            {"id": 1, "original": "SHA256SUMS", "preserved": "pre-rebuild-42-SHA256SUMS"},
            {"id": 2, "original": "git-twig.rb", "preserved": "pre-rebuild-42-git-twig.rb"},
        ])

    def test_refuses_an_asset_that_is_not_there_exactly_once(self):
        with self.assertRaises(ValueError):
            publish_linux_rebuild.rename_plan([], ["SHA256SUMS"], "42")
        with self.assertRaises(ValueError):
            publish_linux_rebuild.rename_plan(
                [{"id": 1, "name": "SHA256SUMS"}, {"id": 2, "name": "SHA256SUMS"}], ["SHA256SUMS"], "42"
            )


if __name__ == "__main__":
    unittest.main()
