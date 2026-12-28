# The tests whose results `pytest_kinds.jsonl` holds, as Lenz's plugin writes them.
import unittest

import pytest

from tests.base import Shared, test_borrowed  # noqa: F401


@pytest.fixture
def broken():
    raise RuntimeError("no database")


@pytest.fixture
def leaky():
    yield 1
    raise RuntimeError("cannot close")


def test_total():
    assert sum([1]) == 1


def test_wrong():
    got = {"a": 1, "b": [1, 2]}
    assert got == {"a": 1, "b": [1, 3]}


@pytest.mark.parametrize("price, want", [(1, 1), (2, 3)], ids=["one: a[b]", "two"])
def test_prices(price, want):
    assert price == want


@pytest.mark.skip(reason="later")
def test_skipped():
    pass


@pytest.mark.xfail(reason="known")
def test_known():
    assert False


@pytest.mark.xfail(strict=True)
def test_strict():
    pass


def test_setup(broken):
    pass


def test_teardown(leaky):
    pass


def test_both(leaky):
    assert "é" == "e"


class TestCart:
    class TestInner:
        def test_deep(self):
            pass

    def test_method(self):
        assert (
            "a b"
            == "a c"
        )


class TestMine(Shared):
    pass


class OldCart(unittest.TestCase):
    def test_equal(self):
        self.assertEqual([1, 2], [1, 3])

    def test_different(self):
        self.assertNotEqual(1, 1)

    def test_subs(self):
        for i in range(4):
            with self.subTest(i=i):
                self.assertEqual(i % 2, 0)


def test_other_values():
    # What was compared here is not what fails.
    with pytest.raises(AssertionError):
        assert [1, 2] == [1, 3]
    raise ValueError("later")


def test_not_equal():
    assert 1 != 1


def test_same_text():
    assert "1" == 1


class Silent:
    def __repr__(self):
        raise RuntimeError("no text")


def test_without_text():
    assert Silent() == 1
