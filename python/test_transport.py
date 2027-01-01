"""Offline regression tests for the AFC upload path. No device required."""
import asyncio
import hashlib
import unittest
from contextlib import AsyncExitStack
from unittest.mock import AsyncMock, patch

import transport as tr


class UploadTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.stack = AsyncExitStack()
        self.addAsyncCleanup(self.stack.aclose)
        self.q = {"device": "test", "hosts": ["test.local"]}
        self.ld = AsyncMock()
        self.ld.paired, self.ld.udid = True, "test"
        self.real_mux = tr.mux_client
        self.mux = self.stack.enter_context(patch.object(tr, "mux_client", return_value=self.ld))
        self.direct = self.stack.enter_context(patch.object(tr, "connect", return_value=(self.ld, "test.local")))
        self.sleep = self.stack.enter_context(patch.object(asyncio, "sleep"))
        self.stage = self.stack.enter_context(patch.object(tr, "stage"))
        self.stack.enter_context(patch.object(tr, "print", create=True))
        self.af = AsyncMock()
        self.af.__aenter__.return_value = self.af
        self.stack.enter_context(patch.object(tr, "AfcService", return_value=self.af))
        self.data = b"x" * (4 * 1024**2) + b"tail"
        self.af.fopen.return_value = 1
        self.af.stat.return_value = {"st_size": 0}
        self.af.get_file_hash.return_value = hashlib.sha1(self.data).digest()

    async def test_wake_then_mux(self):
        self.mux.side_effect = [None, self.ld]
        self.assertEqual((await tr.upload_client(self.q))[1], "mux")
        self.ld.close.assert_awaited_once()
        self.sleep.assert_awaited_once_with(3)

    async def test_no_mux(self):
        self.mux.return_value = None
        self.assertEqual((await tr.upload_client(self.q))[1], "tcp")
        self.ld.close.assert_not_awaited()

    async def test_late_recovery(self):
        self.mux.side_effect = [ConnectionError()] * 5 + [self.ld]
        self.af.stat.side_effect = [{"st_size": 0}, {"st_size": len(self.data)}]
        await tr.upload(self.q, "test", self.data, False)
        self.assertEqual([c.args[0] for c in self.sleep.await_args_list], [2, 5, 10, 20, 30])
        self.direct.assert_not_awaited()

    async def resume(self, digest):
        self.af.stat.side_effect = [{"st_size": n} for n in (0, len(self.data)-1, len(self.data))]
        self.af.fwrite.side_effect = [None, ConnectionError(), None, None]
        self.af.get_file_hash_range.return_value = digest
        await tr.upload(self.q, "test", self.data, False)
        self.af.get_file_hash_range.assert_awaited_once_with("test", 0, len(self.data)-4)

    async def test_prefix_valid(self):
        await self.resume(hashlib.sha1(self.data[:-4]).digest())
        self.af.fseek.assert_awaited_once_with(1, len(self.data)-4)
        self.assertEqual(self.af.fwrite.await_count, 3)
        self.direct.assert_not_awaited()

    async def test_prefix_invalid(self):
        await self.resume(b"invalid")
        self.af.fseek.assert_not_awaited()
        self.assertEqual(self.af.fwrite.await_count, 4)

    async def test_wrong_device(self):
        self.ld.udid = "another"
        with patch.object(tr, "create_using_usbmux", return_value=self.ld):
            self.assertIsNone(await self.real_mux("test"))
        self.ld.close.assert_awaited_once()

    async def test_stale_mux(self):
        self.af.fopen.side_effect = [ConnectionError(), ConnectionError(), 1]
        self.af.stat.side_effect = [{"st_size": 0}, {"st_size": len(self.data)}]
        await tr.upload(self.q, "test", self.data, False)
        self.direct.assert_awaited_once_with(self.q)

    async def test_cancel(self):
        self.af.fwrite.side_effect = asyncio.CancelledError()
        with self.assertRaises(asyncio.CancelledError):
            await tr.upload(self.q, "test", self.data, False)
        self.sleep.assert_not_awaited()

    async def test_full_device(self):
        self.af.fwrite.side_effect = tr.AfcException("full", tr.AfcError.NO_SPACE_LEFT)
        with self.assertRaises(tr.AfcException):
            await tr.upload(self.q, "test", self.data, False)
        self.sleep.assert_not_awaited()

    async def test_integrity_failure(self):
        self.af.stat.side_effect = [{"st_size": 0}, {"st_size": len(self.data)}]
        self.af.get_file_hash.return_value = b"bad"
        with self.assertRaisesRegex(ValueError, "content"):
            await tr.upload(self.q, "test", self.data, False)
        self.sleep.assert_not_awaited()


if __name__ == "__main__":
    unittest.main()
