"""
Tests for the Google Cast media information: state and position while loading, after a wake-up and when a video is left.

:copyright: (c) 2026 by Unfolded Circle ApS.
:license: Mozilla Public License Version 2.0, see LICENSE for more details.
"""

import asyncio
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import AsyncMock, MagicMock, patch

sys.path.insert(0, str(Path(__file__).parent.parent / "src"))

# pylint: disable=wrong-import-position,import-error,protected-access
import tv  # noqa: E402
from media_player import AndroidTVMediaPlayer  # noqa: E402
from pychromecast.controllers.media import MediaController  # noqa: E402
from pychromecast.error import NotConnected, UnsupportedNamespace  # noqa: E402
from ucapi.media_player import Attributes, States  # noqa: E402

YOUTUBE = "com.google.android.youtube.tv"
NETFLIX = "com.netflix.ninja"
HOME = "com.google.android.apps.tv.launcherx"
INTERVAL = 0.01


def media_status(player_state, position=100.0, rate=1.0, title="Clip", duration=600.5):
    """Create a media status. As in pychromecast, ended media still has its information."""
    return SimpleNamespace(
        player_state=player_state,
        current_time=position,
        adjusted_current_time=position,
        playback_rate=rate,
        duration=duration,
        title=title,
        artist="Channel",
        album_name="Series",
        metadata_type=None,
        images=[SimpleNamespace(url="http://192.0.2.1/clip.jpg")],
    )


class CastMediaTest(unittest.IsolatedAsyncioTestCase):
    """Feeds media status messages to a device and checks what the Remote gets."""

    async def asyncSetUp(self):
        """Create a device without network connections, YouTube is in front."""
        self.enterContext(patch("tv.AndroidTVRemote", MagicMock()))
        self.enterContext(patch("tv.MEDIA_STATUS_INTERVAL", INTERVAL))
        self.enterContext(patch("tv.CAST_MEDIA_BINDING_GRACE", INTERVAL * 2))
        config = SimpleNamespace(
            id="test",
            name="test",
            address="192.0.2.1",
            use_chromecast=True,
            use_chromecast_volume=False,
            use_external_metadata=False,
        )
        self.device = tv.AndroidTv("", "", config, asyncio.get_running_loop())
        self.device._homescreen_image = "home image"
        self.device._chromecast_connect = AsyncMock()
        self.device._chromecast = MagicMock()
        self.requests = self.device._chromecast.media_controller.send_message_nocheck
        self.device._atv.is_on = True
        self.device._atv.current_app = YOUTUBE
        self.shown = {Attributes.STATE: States.ON}
        self.changes = []
        self.device.events = SimpleNamespace(emit=self._emit)

    async def asyncTearDown(self):
        """Stop the media status requests."""
        for task in list(self.device._tasks):
            task.cancel()

    def _emit(self, _event, _identifier, update):
        entity = SimpleNamespace(attributes=self.shown)
        changed = AndroidTVMediaPlayer.filter_changed_attributes(entity, update)
        self.changes.append(changed)
        self.shown.update(changed)

    async def cast(self, *args, **kwargs):
        """Receive a media status."""
        await self.device._handle_new_media_status(media_status(*args, **kwargs))

    async def session(self, name, session_id):
        """Receive a cast status."""
        await self.device._handle_new_cast_status(SimpleNamespace(display_name=name, session_id=session_id))

    async def app(self, package):
        """Bring an app to the front."""
        self.device._atv.current_app = package
        await self.device._handle_current_app_updated(package)

    def assert_no_media(self, title):
        """Nothing of the media is left."""
        self.assertEqual(title, self.shown[Attributes.MEDIA_TITLE])
        self.assertEqual("", self.shown[Attributes.MEDIA_ARTIST])
        self.assertEqual("", self.shown[Attributes.MEDIA_ALBUM])
        self.assertEqual(0, self.shown[Attributes.MEDIA_POSITION])
        self.assertEqual(0, self.shown[Attributes.MEDIA_DURATION])
        self.assertEqual("home image", self.shown[Attributes.MEDIA_IMAGE_URL])

    # --- loading after a seek (#324)

    async def test_loading_after_a_seek_is_buffering(self):
        await self.cast("PLAYING", 600, duration=5041)
        await self.cast("PLAYING", 3081, rate=0, duration=5041)
        self.assertEqual(States.BUFFERING, self.shown[Attributes.STATE])
        self.assertEqual(3081, self.shown[Attributes.MEDIA_POSITION])
        await self.cast("PLAYING", 3081.034, rate=1, duration=5041)
        self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])
        # same position, but the Remote has to count from now on
        self.assertEqual(3081, self.changes[-1][Attributes.MEDIA_POSITION])
        self.assertIn(Attributes.MEDIA_POSITION_UPDATED_AT, self.changes[-1])

    async def test_steady_playback_is_not_reported(self):
        await self.cast("PLAYING", 100)
        self.changes.clear()
        await self.cast("PLAYING", 105)
        self.assertEqual([], self.changes)

    # --- wake-up (#324)

    async def test_media_still_plays_after_a_reconnect(self):
        await self.cast("PLAYING", 100)
        await self.device._handle_is_on_updated(True)
        self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])
        self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
        await self.cast("PLAYING", 150)
        self.assertEqual(150, self.shown[Attributes.MEDIA_POSITION])

    async def test_media_ended_before_a_reconnect(self):
        await self.cast("PLAYING", 100)
        await self.device._handle_is_on_updated(True)
        await self.cast("UNKNOWN")
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        self.assert_no_media("YouTube")

    async def test_home_screen_and_idle_app_are_on_after_a_reconnect(self):
        await self.device._handle_is_on_updated(True)
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        await self.cast("PLAYING", 100)
        self.device._atv.current_app = HOME
        await self.device._handle_is_on_updated(True)
        self.assertEqual(States.ON, self.shown[Attributes.STATE])

    # --- a video is left without a report (#149)

    async def test_left_video_is_removed(self):
        await self.cast("PLAYING")
        await self.cast("IDLE")
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        self.assert_no_media("YouTube")
        self.changes.clear()
        await self.cast("IDLE")
        self.assertEqual([], self.changes)

    async def test_status_is_requested_until_the_media_ended(self):
        await self.cast("PLAYING")
        await asyncio.sleep(INTERVAL * 10)
        self.assertGreater(self.requests.call_count, 1)
        await self.cast("PAUSED")
        await asyncio.sleep(INTERVAL * 5)
        self.requests.reset_mock()
        await asyncio.sleep(INTERVAL * 10)
        self.assertGreater(self.requests.call_count, 1)
        await self.cast("IDLE")
        await asyncio.sleep(INTERVAL * 3)
        self.requests.reset_mock()
        await asyncio.sleep(INTERVAL * 10)
        self.requests.assert_not_called()
        # and again for the next video
        await self.cast("PLAYING", title="Next")
        await asyncio.sleep(INTERVAL * 10)
        self.requests.assert_called()

    async def test_only_one_request_task(self):
        for position in range(5):
            await self.cast("PLAYING", position)
        self.assertEqual(1, len(self.device._tasks))

    async def test_background_app_is_not_asked(self):
        await self.cast("PLAYING")
        for package in (HOME, NETFLIX):
            await self.app(package)
            await asyncio.sleep(INTERVAL * 3)
            self.requests.reset_mock()
            await asyncio.sleep(INTERVAL * 5)
            self.requests.assert_not_called()
        await self.app(YOUTUBE)
        await asyncio.sleep(INTERVAL * 5)
        self.requests.assert_called()

    async def test_cast_from_a_phone_starts_on_the_home_screen(self):
        self.device._atv.current_app = HOME
        await self.cast("PLAYING")
        await self.app(YOUTUBE)
        await asyncio.sleep(INTERVAL * 5)
        self.requests.assert_called()

    async def test_switching_to_another_app_removes_the_media(self):
        # original report of #149, see also #76
        await self.session("YouTube", "s1")
        await self.cast("PLAYING")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(NETFLIX)
        self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])
        self.assert_no_media("Netflix")
        # whatever the background app reports
        for status in (("PLAYING", 200), ("PAUSED", 201), ("IDLE", 0), ("PLAYING", 5)):
            await self.cast(*status)
            self.assertEqual(States.PLAYING, self.shown[Attributes.STATE], status)
            self.assert_no_media("Netflix")

    async def test_media_returns_with_its_app(self):
        await self.cast("PLAYING", 100)
        await asyncio.sleep(INTERVAL * 3)
        for other in (NETFLIX, HOME):
            await self.app(other)
            self.assertNotEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
            self.device._cast_media_status.adjusted_current_time += 50
            await self.app(YOUTUBE)
            self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
            self.assertEqual("Channel", self.shown[Attributes.MEDIA_ARTIST])
            self.assertEqual("http://192.0.2.1/clip.jpg", self.shown[Attributes.MEDIA_IMAGE_URL])
            self.assertEqual(600, self.shown[Attributes.MEDIA_DURATION])
            self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])
        self.assertEqual(200, self.shown[Attributes.MEDIA_POSITION])

    async def test_another_app_after_a_reconnect(self):
        await self.cast("PLAYING")
        self.device._atv.current_app = NETFLIX
        await self.device._handle_is_on_updated(True)
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        self.assert_no_media("Netflix")

    async def test_new_media_in_the_next_app(self):
        await self.session("YouTube", "s1")
        await self.cast("PLAYING")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(NETFLIX)
        await self.cast("UNKNOWN")
        await self.session("Netflix", "s2")
        await self.cast("PLAYING", 7, title="Film")
        self.assertEqual("Film", self.shown[Attributes.MEDIA_TITLE])
        self.assertEqual(7, self.shown[Attributes.MEDIA_POSITION])

    async def test_name_of_a_background_session_is_not_shown(self):
        await self.session("YouTube", "s1")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(NETFLIX)
        await self.session("YouTube", "s1")
        self.assertEqual("Netflix", self.shown[Attributes.MEDIA_TITLE])
        await self.session("Other", "s2")
        self.assertEqual("Other", self.shown[Attributes.MEDIA_TITLE])

    async def test_session_that_already_ran_in_the_background(self):
        self.device._atv.current_app = NETFLIX
        await self.session("YouTube", "s1")
        await self.cast("PAUSED")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(YOUTUBE)
        self.assertEqual(States.PAUSED, self.shown[Attributes.STATE])
        self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
        await self.app(NETFLIX)
        self.assert_no_media("Netflix")

    async def test_keyboard_of_the_tv_is_not_another_app(self):
        await self.app(YOUTUBE)
        await self.app(tv.PLACEHOLDER_APP)
        await self.cast("PLAYING")
        self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
        self.changes.clear()
        await self.app(tv.PLACEHOLDER_APP)
        self.assertEqual([], self.changes)

    async def test_unknown_app_does_not_hide_media(self):
        await self.session("YouTube", "s1")
        await self.cast("PLAYING", 100)
        await asyncio.sleep(INTERVAL * 3)
        # a new connection doesn't know the app yet, and some TVs don't report it again
        self.device._atv.current_app = ""
        await self.device._handle_is_on_updated(True)
        self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])
        await self.app("")
        await self.cast("PLAYING", 200)
        self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
        self.assertEqual(200, self.shown[Attributes.MEDIA_POSITION])
        await self.app(NETFLIX)
        self.assert_no_media("Netflix")

    async def test_cast_from_a_phone_with_a_slow_unknown_app(self):
        await self.app(NETFLIX)
        await self.session("Default Media Receiver", "s1")
        await asyncio.sleep(INTERVAL * 3)
        await self.app("com.example.receiver")
        await self.cast("PLAYING")
        self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
        await asyncio.sleep(INTERVAL * 3)
        # only once: the next media in the background doesn't belong to the app in front
        await self.app(NETFLIX)
        await self.cast("IDLE")
        await self.cast("PLAYING")
        self.assert_no_media("Netflix")

    async def test_media_stopped_in_the_background(self):
        await self.cast("PLAYING", 100)
        await asyncio.sleep(INTERVAL * 3)
        await self.app(HOME)
        # still playing as far as known
        self.device._cast_media_status.adjusted_current_time = 400
        await self.app(YOUTUBE)
        self.assertEqual(400, self.shown[Attributes.MEDIA_POSITION])
        await self.cast("PLAYING", 101)
        self.assertEqual(101, self.shown[Attributes.MEDIA_POSITION])

    async def test_live_stream_without_a_duration(self):
        for duration in (-1, None):
            await self.cast("PLAYING", 100, duration=duration)
            self.assertEqual(100, self.shown[Attributes.MEDIA_POSITION])

    async def test_media_starts_while_the_app_is_looked_up(self):
        await self.cast("PAUSED")
        await asyncio.sleep(INTERVAL * 3)
        lookup = self.device._apply_current_app_metadata

        async def slow(package):
            await asyncio.sleep(INTERVAL)
            return await lookup(package)

        self.device._apply_current_app_metadata = slow

        async def start_media():
            await asyncio.sleep(INTERVAL / 2)
            await self.session("Other", "s2")
            await self.cast("PLAYING", title="Song")

        await asyncio.gather(self.app(NETFLIX), start_media())
        self.assertEqual("Song", self.shown[Attributes.MEDIA_TITLE])
        self.assertEqual("Channel", self.shown[Attributes.MEDIA_ARTIST])

    async def test_app_opened_later_is_not_the_media_app(self):
        self.device._atv.current_app = HOME
        await self.cast("PAUSED")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(NETFLIX)
        await asyncio.sleep(INTERVAL * 5)
        self.requests.assert_not_called()

    async def test_paused_media_stays_paused_when_its_app_returns(self):
        await self.cast("PAUSED")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(HOME)
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        await self.app(NETFLIX)
        self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])
        self.assertEqual(States.ON, self.device.current_state)
        await self.app(YOUTUBE)
        self.assertEqual(States.PAUSED, self.shown[Attributes.STATE])
        self.assertEqual(States.PAUSED, self.device.current_state)
        await self.cast("PAUSED")
        self.assertEqual(States.PAUSED, self.shown[Attributes.STATE])
        self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])

    async def test_app_without_a_media_session(self):
        # The real controller, only sending is replaced. It keeps the old status after an empty one.
        controller = MediaController()
        controller.register_status_listener(self.device)
        socket_client = MagicMock()
        empty = {"type": "MEDIA_STATUS", "status": []}

        def send(_namespace, _message, *, callback_function, **_kwargs):
            controller.receive_message(None, empty)
            callback_function(True, empty)

        socket_client.send_app_message.side_effect = send
        controller.registered(socket_client)
        self.device._chromecast = SimpleNamespace(media_controller=controller)
        playing = {"playerState": "PLAYING", "currentTime": 5, "media": {"metadata": {"title": "Clip"}}}
        controller.receive_message(None, {"type": "MEDIA_STATUS", "status": [playing]})
        await asyncio.sleep(INTERVAL / 2)
        self.assertEqual("Clip", self.shown[Attributes.MEDIA_TITLE])
        await asyncio.sleep(INTERVAL * 10)
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        self.assertEqual("YouTube", self.shown[Attributes.MEDIA_TITLE])
        controller.receive_message(None, empty)
        await asyncio.sleep(INTERVAL)
        self.assertEqual("YouTube", self.shown[Attributes.MEDIA_TITLE], "not shown again")

    async def test_media_continued_after_a_wake_up_is_asked(self):
        self.device._atv.current_app = HOME
        await self.cast("PAUSED")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(YOUTUBE)
        await self.cast("PLAYING", title="New")
        self.assertEqual(States.PLAYING, self.device.current_state)
        await asyncio.sleep(INTERVAL * 5)
        self.requests.assert_called()

    async def test_app_reported_late(self):
        self.device._atv.current_app = None
        await self.cast("PAUSED")
        await asyncio.sleep(INTERVAL * 3)
        await self.app(YOUTUBE)
        self.assertEqual(States.PAUSED, self.shown[Attributes.STATE])
        self.requests.reset_mock()
        await asyncio.sleep(INTERVAL * 5)
        self.requests.assert_called()

    async def test_request_never_launches_an_app(self):
        # The real controller, only sending is replaced
        socket_client = MagicMock()
        socket_client.app_namespaces = []
        socket_client.send_app_message.side_effect = UnsupportedNamespace("media")
        controller = MediaController()
        controller.registered(socket_client)
        self.device._chromecast = SimpleNamespace(media_controller=controller)
        await self.cast("PLAYING")
        await asyncio.sleep(INTERVAL * 10)
        self.assertEqual(
            [{"type": "GET_STATUS"}], [call.args[1] for call in socket_client.send_app_message.call_args_list]
        )
        socket_client.receiver_controller.launch_app.assert_not_called()
        self.assertEqual(States.ON, self.shown[Attributes.STATE])

    async def test_media_app_no_longer_running(self):
        await self.cast("PLAYING")
        self.requests.side_effect = UnsupportedNamespace("media")
        await asyncio.sleep(INTERVAL * 10)
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        self.assert_no_media("YouTube")
        self.assertEqual(0, len(self.device._tasks))

    async def test_failed_request_is_repeated(self):
        await self.cast("PLAYING")
        for error in (NotConnected("not connected"), TypeError("torn down")):
            self.requests.reset_mock()
            self.requests.side_effect = error
            await asyncio.sleep(INTERVAL * 10)
            self.assertGreater(self.requests.call_count, 1)
            self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])

    async def test_tv_off(self):
        await self.cast("PLAYING")
        self.device._atv.is_on = False
        await self.device._handle_is_on_updated(False)
        await asyncio.sleep(INTERVAL * 3)
        self.assertEqual(0, len(self.device._tasks))
        await self.cast("IDLE")
        self.assertEqual(States.OFF, self.shown[Attributes.STATE])

    async def test_home_button_while_the_app_is_looked_up(self):
        await self.cast("PLAYING")
        lookup = self.device._apply_current_app_metadata

        async def slow(package):
            await asyncio.sleep(INTERVAL if package == YOUTUBE else 0)
            return await lookup(package)

        self.device._apply_current_app_metadata = slow
        await asyncio.gather(self.cast("IDLE"), self.app(HOME))
        self.assertNotEqual("YouTube", self.shown[Attributes.SOURCE])
        self.assert_no_media("")

    async def test_home_button_during_a_reconnect(self):
        await self.cast("PLAYING")

        async def connect():
            self.device._atv.current_app = HOME

        self.device._chromecast_connect = connect
        await self.device._handle_is_on_updated(True)
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        self.assertEqual("", self.shown[Attributes.MEDIA_TITLE])

    async def test_tv_that_reports_no_app(self):
        self.device._atv.current_app = None
        self.device._media_app = "Cast app"
        await self.cast("PLAYING")
        await asyncio.sleep(INTERVAL * 5)
        self.requests.assert_called()
        await self.cast("IDLE")
        self.assertEqual(States.ON, self.shown[Attributes.STATE])
        self.assert_no_media("Cast app")

    async def test_new_media_while_the_app_is_looked_up(self):
        await self.cast("PLAYING")
        lookup = self.device._apply_current_app_metadata

        async def slow(package):
            await asyncio.sleep(INTERVAL)
            return await lookup(package)

        self.device._apply_current_app_metadata = slow
        await asyncio.gather(self.cast("IDLE"), self.cast("PLAYING", 5, title="Next"))
        self.assertEqual(States.PLAYING, self.shown[Attributes.STATE])
        self.assertEqual("Next", self.shown[Attributes.MEDIA_TITLE])


if __name__ == "__main__":
    unittest.main()
