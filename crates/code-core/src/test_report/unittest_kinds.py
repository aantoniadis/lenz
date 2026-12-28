# The tests whose results `unittest_kinds.jsonl` holds, as Lenz's reporter writes them.
import unittest

from tests.base import Shared


class AsyncTest(unittest.IsolatedAsyncioTestCase):
    async def test_later(self):
        self.assertEqual("a", "b")


class AwayTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        raise unittest.SkipTest("no server")

    def test_away(self):
        pass


class CartTest(unittest.TestCase):
    def test_different(self):
        self.assertNotEqual(1, 1)

    @unittest.expectedFailure
    def test_fixed(self):
        pass

    @unittest.expectedFailure
    def test_known(self):
        self.assertEqual(1, 2)

    def test_other(self):
        assert 1 == 2

    def test_raises(self):
        raise ValueError("no\ndatabase")

    @unittest.skip("later")
    def test_skipped(self):
        pass

    def test_some_skipped(self):
        with self.subTest("away"):
            self.skipTest("no server")

    def test_subs(self):
        for i in range(4):
            with self.subTest(i=i):
                self.assertEqual(i % 2, 0)

    def test_total(self):
        self.assertEqual(sum([1]), 1)

    def test_wrong(self):
        self.assertEqual(
            {"a": 1, "b": [1, 2]},
            {"a": 1, "b": [1, 3]},
        )


class CloseTest(unittest.TestCase):
    def tearDown(self):
        raise RuntimeError("cannot close")

    def test_both(self):
        self.assertEqual("é", "e")


class MineTest(Shared, unittest.TestCase):
    pass


class OpenTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        raise RuntimeError("no database")

    def test_open(self):
        pass


@unittest.skip("not yet")
class PlannedTest(unittest.TestCase):
    def test_planned(self):
        pass
