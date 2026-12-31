"""
This module implements the Android TV communication of the Remote Two integration driver.

:copyright: (c) 2023-2024 by Unfolded Circle ApS.
:license: Mozilla Public License Version 2.0, see LICENSE for more details.
"""

# pylint: disable=too-many-lines

import asyncio
import logging
import os
import socket
import time
from asyncio import AbstractEventLoop, Lock, timeout
from enum import IntEnum
from functools import wraps
from typing import Any, Awaitable, Callable, Concatenate, Coroutine, ParamSpec, TypeVar

import pychromecast
import ucapi
from androidtvremote2 import (
    AndroidTVRemote,
    CannotConnect,
    ConnectionClosed,
    InvalidAuth,
    VoiceStream,
)
from pychromecast import CastStatus, CastStatusListener, Chromecast, RequestTimeout
from pychromecast.controllers.media import (
    MEDIA_PLAYER_STATE_BUFFERING,
    MEDIA_PLAYER_STATE_IDLE,
    MEDIA_PLAYER_STATE_PAUSED,
    MEDIA_PLAYER_STATE_PLAYING,
    MEDIA_PLAYER_STATE_UNKNOWN,
    METADATA_TYPE_GENERIC,
    METADATA_TYPE_MOVIE,
    METADATA_TYPE_MUSICTRACK,
    METADATA_TYPE_TVSHOW,
    MediaStatus,
    MediaStatusListener,
)
from pychromecast.error import PyChromecastError, UnsupportedNamespace
from pychromecast.socket_client import ConnectionStatus, ConnectionStatusListener
from pyee.asyncio import AsyncIOEventEmitter
from ucapi import media_player
from ucapi.media_player import Attributes as MediaAttr
from ucapi.media_player import MediaContentType

import apps
import discover
import inputs
from config import AtvDevice
from external_metadata import (
    encode_icon_to_data_uri,
    get_app_metadata,
    get_resized_image_url,
)
from profiles import KeyPress, Profile
from util import filter_data_img_properties

_LOG = logging.getLogger(__name__)

CONNECTION_TIMEOUT: float = 10.0
"""Android TV device connection timeout in seconds."""
BACKOFF_MAX: int = 30
"""Maximum backoff duration in seconds."""
MIN_RECONNECT_DELAY: float = 0.5
BACKOFF_FACTOR: float = 1.5

RECONNECT_DISCOVERY_DELAY = 30  # seconds before starting IP rediscovery (don't fight fast transient blips)
RECONNECT_DISCOVERY_INTERVAL = 30  # seconds between IP rediscovery attempts

MEDIA_STATUS_INTERVAL = 5  # seconds between Google Cast media status requests while media is playing or paused
# Reported by some TVs while the on-screen keyboard is active: a placeholder, not an app that was opened
PLACEHOLDER_APP = "com.google.android.tv.remote.service"

CAST_MEDIA_BINDING_GRACE = 3  # seconds after the start of Google Cast media in which its app may come to the front

LONG_PRESS_DELAY: float = 0.8


class Events(IntEnum):
    """Internal driver events."""

    CONNECTING = 0
    CONNECTED = 1
    DISCONNECTED = 2
    PAIRED = 3
    AUTH_ERROR = 4
    UPDATE = 5
    IP_ADDRESS_CHANGED = 6


class DeviceState(IntEnum):
    """Android TV device connection state."""

    IDLE = 0
    INITIALIZING = 1
    INITIALIZED = 2
    START_PAIRING = 3
    PAIRING_STARTED = 4
    FINISH_PAIRING = 5
    FINISHED_PAIRING = 6
    DISCONNECTED = 10
    CONNECTING = 11
    CONNECTED = 12
    TIMEOUT = 20
    ERROR = 30
    AUTH_ERROR = 31
    PAIRING_ERROR = 32


GOOGLE_CAST_MEDIA_TYPES_MAP = {
    METADATA_TYPE_GENERIC: MediaContentType.VIDEO,
    METADATA_TYPE_MOVIE: MediaContentType.MOVIE,
    METADATA_TYPE_MUSICTRACK: MediaContentType.MUSIC,
    METADATA_TYPE_TVSHOW: MediaContentType.TV_SHOW,
}

GOOGLE_CAST_MEDIA_STATES_MAP = {
    MEDIA_PLAYER_STATE_UNKNOWN: media_player.States.ON,
    MEDIA_PLAYER_STATE_IDLE: media_player.States.ON,
    MEDIA_PLAYER_STATE_BUFFERING: media_player.States.BUFFERING,
    MEDIA_PLAYER_STATE_PAUSED: media_player.States.PAUSED,
    MEDIA_PLAYER_STATE_PLAYING: media_player.States.PLAYING,
}

_AndroidTvT = TypeVar("_AndroidTvT", bound="AndroidTv")
_P = ParamSpec("_P")


# Adapted from Home Assistant `async_log_errors` in
# https://github.com/home-assistant/core/blob/fd1f0b0efeb5231d3ee23d1cb2a10cdeff7c23f1/homeassistant/components/denonavr/media_player.py
def async_handle_atvlib_errors(
    func: Callable[Concatenate[_AndroidTvT, _P], Awaitable[ucapi.StatusCodes | None]],
) -> Callable[Concatenate[_AndroidTvT, _P], Coroutine[Any, Any, ucapi.StatusCodes | None]]:
    """Log errors occurred when calling an Android TV device.

    Decorates methods of AndroidTv class.

    Taken from Home-Assistant
    """

    @wraps(func)
    async def wrapper(self: _AndroidTvT, *args: _P.args, **kwargs: _P.kwargs) -> ucapi.StatusCodes:
        try:
            # use the same exceptions as the func is throwing (e.g. AndroidTVRemote.send_key_command)
            state = self.state
            if state != DeviceState.CONNECTED:
                if state in (DeviceState.DISCONNECTED, DeviceState.CONNECTING) or self.is_on is None:
                    raise ConnectionClosed("Disconnected from device")
                if state in (DeviceState.AUTH_ERROR, DeviceState.PAIRING_ERROR):
                    raise InvalidAuth("Invalid authentication, device requires to be paired again")
                raise CannotConnect(f"Device connection not active (state={state})")

            # workaround for "swallowed commands" since _atv.send_key_command doesn't provide a result
            # pylint: disable=protected-access
            if not self._has_live_connection():
                _LOG.warning(
                    "[%s] Command dropped, remote protocol not active; reconnection is in progress.",
                    self.log_id,
                )
                # Reconnection is owned by androidtvremote2.keep_reconnecting(); do not spawn a competing connect.
                return ucapi.StatusCodes.SERVICE_UNAVAILABLE

            return await func(self, *args, **kwargs)
        except (CannotConnect, ConnectionClosed) as ex:
            _LOG.warning("[%s] Command failed, connection down: %s", self.log_id, ex)
            # Reconnection is owned by androidtvremote2.keep_reconnecting(); do not spawn a competing connect.
            return ucapi.StatusCodes.SERVICE_UNAVAILABLE
        except InvalidAuth as ex:
            _LOG.error("[%s] Cannot send command: %s", self.log_id, ex)
            return ucapi.StatusCodes.CONFLICT
        except ValueError as ex:
            _LOG.error("[%s] Cannot send command, invalid key_code: %s", self.log_id, ex)
            return ucapi.StatusCodes.BAD_REQUEST

    return wrapper


# pylint: disable=too-many-public-methods
class AndroidTv(CastStatusListener, MediaStatusListener, ConnectionStatusListener):
    """Representing an Android TV device."""

    _homescreen_image = None

    # pylint: disable=R0917
    def __init__(
        self,
        certfile: str,
        keyfile: str,
        device_config: AtvDevice,
        profile: Profile | None = None,
        loop: AbstractEventLoop | None = None,
    ):
        """
        Create instance with given IP address of Android TV device.

        :param certfile: filename that contains the client certificate in PEM format.
        :param keyfile: filename that contains the public key in PEM format.
        :param device_config: device configuration of the Android TV.
        :param profile: Device profile used for command mappings.
        :param loop: event loop. Used for connections and futures.
        """
        self._device_config = device_config
        self._state: DeviceState = DeviceState.IDLE
        self._name: str = device_config.name
        self._loop: AbstractEventLoop = loop or asyncio.get_running_loop()
        self.events = AsyncIOEventEmitter(self._loop)

        name = os.getenv("UC_CLIENT_NAME", socket.gethostname().split(".", 1)[0])
        self._atv: AndroidTVRemote = AndroidTVRemote(
            client_name=name,
            certfile=certfile,
            keyfile=keyfile,
            host=device_config.address,
            loop=self._loop,
            enable_voice=True,
        )
        self._identifier: str | None = device_config.id
        self._profile: Profile | None = profile
        self._connection_attempts: int = 0
        self._reconnect_delay: float = MIN_RECONNECT_DELAY

        # Hook up callbacks
        self._atv.add_is_on_updated_callback(self._is_on_updated)
        self._atv.add_current_app_updated_callback(self._current_app_updated)
        self._atv.add_volume_info_updated_callback(self._volume_info_updated)
        self._atv.add_is_available_updated_callback(self._is_available_updated)
        self._chromecast: Chromecast | None = None
        self._media_title: str | None = None
        self._media_app: str | None = None
        self._media_album: str | None = None
        self._media_artist: str | None = None
        self._media_position = 0
        self._media_duration = 0
        self._last_update_position_time: float = 0
        self._media_type: MediaContentType | None = None
        self._media_image_url: str | None = None
        self._app_image_url: str = ""
        self._use_app_url = not device_config.use_chromecast
        self._player_state = media_player.States.ON
        self._media_status_task: asyncio.Task | None = None
        # The app the active Google Cast media belongs to, None if not known
        self._cast_media_app: str | None = None
        self._cast_media_started: float = 0
        self._cast_media_status: MediaStatus | None = None
        self._last_app: str = ""
        self._cast_session_id: str | None = None
        self._cast_session_name: str | None = None
        # Whether the session already reported media
        self._cast_media_seen = False
        self._muted = False
        self._connect_lock = Lock()
        self._tasks: set[asyncio.Task] = set()
        self._ip_rediscovery_task: asyncio.Task | None = None

    def __del__(self):
        """Destructs instance, disconnect AndroidTVRemote."""
        self._atv.disconnect()

    async def init(self, max_timeout: int | None = None) -> bool:
        """
        Initialize Android TV instance.

        Connect to the Android TV and create a certificate if missing.

        :param max_timeout: optional maximum timeout in seconds to try connecting to the device. Default: no timeout.
        :return: True if connected or connecting, False if timeout occurred.
        """
        # one-time initialization
        if self._homescreen_image is None:
            self._homescreen_image = await encode_icon_to_data_uri("config://androidtv.png")

        if self._state in (DeviceState.INITIALIZING, DeviceState.CONNECTING):
            _LOG.debug("[%s] Skipping init task: connection task already running", self.log_id)
            return True
        self._state = DeviceState.INITIALIZING

        if await self._atv.async_generate_cert_if_missing():
            _LOG.debug("[%s] Generated new certificate", self.log_id)

        request_start = None
        success = False
        start = time.time()

        while not success:
            try:
                _LOG.debug(
                    "[%s] Retrieving device information from %s (timeout=%.1fs)",
                    self.log_id,
                    self._atv.host,
                    CONNECTION_TIMEOUT,
                )
                # Limit connection time for async_get_name_and_mac: if a previous pairing screen is still shown,
                # this would hang for a long time (often minutes)!
                request_start = time.time()
                async with timeout(CONNECTION_TIMEOUT):
                    name, mac = await self._atv.async_get_name_and_mac()
                success = True
                self._connection_attempts = 0
                self._reconnect_delay = MIN_RECONNECT_DELAY
            except (CannotConnect, ConnectionClosed, asyncio.TimeoutError) as ex:
                if max_timeout and time.time() - start > max_timeout:
                    self._state = DeviceState.TIMEOUT
                    _LOG.error(
                        "[%s] Abort connecting after %ds: device %s not reachable on %s. %s",
                        self.log_id,
                        max_timeout,
                        self._identifier,
                        self._atv.host,
                        ex,
                    )
                    return False
                await self._handle_connection_failure(time.time() - request_start, ex)
            except InvalidAuth as ex:
                self._state = DeviceState.AUTH_ERROR
                _LOG.error(
                    "[%s] Authentication error while initializing device %s: %s",
                    self.log_id,
                    self._atv.host,
                    ex,
                )
                return False

        if not self._name:
            self._name = name
        self._identifier = mac.replace(":", "")

        self._state = DeviceState.INITIALIZED
        _LOG.debug("[%s] Android TV initialized", self.log_id)
        return True

    @property
    def state(self) -> DeviceState:
        """Return the device state."""
        return self._state

    @property
    def identifier(self) -> str:
        """
        Return the device identifier.

        :raises ValueError: if no identifier is set
        """
        if not self._identifier:
            raise ValueError("Instance not initialized, no identifier available")
        return self._identifier

    @property
    def log_id(self) -> str:
        """Return a log identifier."""
        return self._name if self._name else self._identifier

    @property
    def name(self) -> str:
        """Return the device name."""
        return self._name

    @property
    def address(self) -> str:
        """Return the IP address of the device."""
        return self._atv.host

    @property
    def device_info(self) -> dict[str, str] | None:
        """Device info (manufacturer, model, sw_version)."""
        return self._atv.device_info

    @property
    def is_on(self) -> bool | None:
        """Whether the Android TV is on or off. Returns None if not connected."""
        return self._atv.is_on

    @property
    def device_config(self) -> AtvDevice:
        """Return current device configuration."""
        return self._device_config

    @property
    def is_voice_enabled(self) -> bool | None:
        """Whether voice commands are enabled on the Android TV.

        Depends on the requested feature at AndroidTVRemote initialization and the supported
        features of the device.
        :return: True if voice commands are enabled, False otherwise. None if not connected.
        """
        return self._atv.is_voice_enabled

    @property
    def media_title(self) -> str | None:
        """Return media title."""
        if self._media_title and self._media_title != "":
            return self._media_title
        if self._media_app in apps.IdMappings:
            return apps.IdMappings[self._media_app]
        return self._media_app

    @property
    def volume_level(self) -> float | None:
        """Returns the volume level if supported and enabled."""
        if not self.device_config.use_chromecast_volume:
            return None
        if self._chromecast:
            return self._chromecast.status.volume_level
        return 0

    @property
    def player_state(self) -> media_player.States:
        """Return the media player state."""
        return self._player_state

    @property
    def _front_app(self) -> str:
        """Return the package name of the app in front, empty if the TV doesn't report it."""
        app = self._atv.current_app or ""
        return self._last_app if app == PLACEHOLDER_APP else app

    @property
    def current_state(self) -> media_player.States:
        """Return the state of a TV that is on: the player state while the media app is in front, otherwise ON."""
        if self._is_cast_media_app(self._front_app):
            return self._player_state
        return media_player.States.ON

    @property
    def attributes(self) -> dict[str, Any]:
        """Return the device attributes."""
        attributes = {
            MediaAttr.STATE: self._player_state,
            MediaAttr.MUTED: self._muted,
            MediaAttr.MEDIA_TYPE: self._media_type if self._media_type else "",
            MediaAttr.MEDIA_IMAGE_URL: self._media_image_url if self._media_image_url else "",
            MediaAttr.MEDIA_TITLE: self.media_title if self.media_title else "",
            MediaAttr.MEDIA_ALBUM: self._media_album if self._media_album else "",
            MediaAttr.MEDIA_ARTIST: self._media_artist if self._media_artist else "",
            MediaAttr.MEDIA_POSITION: self._media_position,
            MediaAttr.MEDIA_DURATION: self._media_duration,
        }
        if self.device_config.use_chromecast_volume:
            attributes[MediaAttr.VOLUME] = self.volume_level
        return attributes

    def _backoff(self) -> float:
        delay = self._reconnect_delay * BACKOFF_FACTOR
        if delay >= BACKOFF_MAX:
            self._reconnect_delay = BACKOFF_MAX
        else:
            self._reconnect_delay = delay
        return self._reconnect_delay

    async def start_pairing(self) -> ucapi.StatusCodes:
        """
        Start the pairing process.

        :return: OK if started,
                 SERVICE_UNAVAILABLE if connection can't be established,
                 SERVER_ERROR if connection was closed during pairing.
        """
        try:
            self._state = DeviceState.START_PAIRING
            await self._atv.async_start_pairing()
            self._state = DeviceState.PAIRING_STARTED
            return ucapi.StatusCodes.OK
        except (CannotConnect, ConnectionClosed) as ex:
            self._state = DeviceState.PAIRING_ERROR
            _LOG.error("[%s] Failed to start pairing: %s", self.log_id, ex)
            return ucapi.StatusCodes.SERVICE_UNAVAILABLE
        except InvalidAuth as ex:
            self._state = DeviceState.AUTH_ERROR
            _LOG.error("[%s] Authentication error in start pairing: %s", self.log_id, ex)
            return ucapi.StatusCodes.UNAUTHORIZED

    async def finish_pairing(self, pin: str) -> ucapi.StatusCodes:
        """
        Finish the pairing process.

        :param pin: pairing code shown on the Android TV.
        :return: OK if succeeded,
                 UNAUTHORIZED if pairing was unsuccessful,
                 SERVICE_UNAVAILABLE if connection was lost, e.g. user pressed cancel on the Android TV.
        """
        try:
            self._state = DeviceState.FINISH_PAIRING
            await self._atv.async_finish_pairing(pin)
            self._state = DeviceState.FINISHED_PAIRING
            return ucapi.StatusCodes.OK
        except InvalidAuth as ex:
            self._state = DeviceState.AUTH_ERROR
            _LOG.error("[%s] Invalid pairing code. Error: %s", self.log_id, ex)
            return ucapi.StatusCodes.UNAUTHORIZED
        except (CannotConnect, ConnectionClosed) as ex:
            self._state = DeviceState.PAIRING_ERROR
            _LOG.error("[%s] Initialize pair again. Error: %s", self.log_id, ex)
            return ucapi.StatusCodes.SERVICE_UNAVAILABLE

    def _track(self, coro) -> asyncio.Task:
        """Create a background task, keep a reference to it and surface its exception if it fails."""
        task = self._loop.create_task(coro)
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)
        task.add_done_callback(self._log_task_exception)
        return task

    @staticmethod
    def _log_task_exception(task: asyncio.Task) -> None:
        """Log the exception of a finished background task, if any."""
        if not task.cancelled() and task.exception() is not None:
            _LOG.error("[androidtv] Background task failed: %s", task.exception())

    def _has_live_connection(self) -> bool:
        """Return True only if the underlying transport is actually open."""
        # pylint: disable=protected-access
        proto = self._atv._remote_message_protocol
        return bool(proto and proto.transport and not proto.transport.is_closing())

    # pylint: disable=too-many-statements,too-many-return-statements,too-many-branches
    async def connect(self, max_timeout: int | None = None) -> bool:
        """
        Connect to Android TV.

        :param max_timeout: optional maximum timeout in seconds to try connecting to the device. Default: no timeout.
        :return: True if connected or connecting, False if timeout or authentication error occurred.
        """
        # if we are already connecting, simply ignore further connect calls
        if self._connect_lock.locked():
            _LOG.debug("[%s] Connection task already running", self.log_id)
            return True

        await self._connect_lock.acquire()

        if self._has_live_connection():
            _LOG.debug("[%s] Android TV is already connected", self.log_id)
            # just to make sure the state is up-to-date
            self.events.emit(Events.CONNECTED, self._identifier)
            self._connect_lock.release()
            return True

        self._state = DeviceState.CONNECTING
        # disconnect first for a clean state if the connection is in limbo
        self._atv.disconnect()

        request_start = None
        success = False
        start = time.time()

        while not success:
            try:
                _LOG.debug(
                    "[%s] Connecting Android TV %s on %s (timeout=%.1fs)",
                    self.log_id,
                    self._identifier,
                    self._atv.host,
                    CONNECTION_TIMEOUT,
                )
                self.events.emit(Events.CONNECTING, self._identifier)
                request_start = time.time()
                async with timeout(CONNECTION_TIMEOUT):
                    await self._atv.async_connect()
                success = True
                self._connection_attempts = 0
                self._reconnect_delay = MIN_RECONNECT_DELAY
            except InvalidAuth:
                self._state = DeviceState.AUTH_ERROR
                _LOG.error("[%s] Invalid authentication for %s", self.log_id, self._identifier)
                self.events.emit(Events.AUTH_ERROR, self._identifier)
                break
            except (CannotConnect, ConnectionClosed, asyncio.TimeoutError) as ex:
                if max_timeout and time.time() - start > max_timeout:
                    self._state = DeviceState.TIMEOUT
                    _LOG.error(
                        "[%s] Abort connecting after %ds: device %s not reachable on %s. %s",
                        self.log_id,
                        max_timeout,
                        self._identifier,
                        self._atv.host,
                        ex,
                    )
                    break
                await self._handle_connection_failure(time.time() - request_start, ex)
            except Exception as ex:
                self._state = DeviceState.ERROR
                _LOG.error(
                    "[%s] Fatal error connecting Android TV %s on %s: %s",
                    self.log_id,
                    self._identifier,
                    self._atv.host,
                    ex,
                )
                break

        self._connect_lock.release()
        if not success:
            if self._state == DeviceState.CONNECTING:
                self._state = DeviceState.ERROR
            return False

        def _handle_invalid_auth() -> None:
            self._state = DeviceState.AUTH_ERROR
            _LOG.error(
                "[%s] Invalid authentication for %s while reconnecting",
                self.log_id,
                self._identifier,
            )
            self.events.emit(Events.AUTH_ERROR, self._identifier)

        self._atv.keep_reconnecting(_handle_invalid_auth)

        device_info = self._atv.device_info
        _LOG.info("[%s] Device information: %s", self.log_id, device_info)

        self._update_app_list()
        self._state = DeviceState.CONNECTED
        self.events.emit(Events.CONNECTED, self._identifier)

        # Connect to Chromecast if supported
        await self._chromecast_connect()
        return True

    async def _chromecast_connect(self) -> None:
        if not self._device_config.use_chromecast:
            return
        # tear down any previous instance off-loop
        if self._chromecast is not None:
            old, self._chromecast = self._chromecast, None
            await self._loop.run_in_executor(None, self._safe_cast_disconnect, old)

        def _blocking_connect():
            cast = pychromecast.get_chromecast_from_host(
                host=(self._atv.host, None, None, None, None),
                tries=1,  # do NOT retry on-thread; reconnection is handled elsewhere
                timeout=CONNECTION_TIMEOUT,
                retry_wait=CONNECTION_TIMEOUT,
            )
            cast.register_status_listener(self)
            cast.socket_client.media_controller.register_status_listener(self)
            cast.register_connection_listener(self)
            _LOG.info("[%s] Chromecast connecting", self.log_id)
            try:
                cast.wait(timeout=CONNECTION_TIMEOUT)
                _LOG.info("[%s] Chromecast connected", self.log_id)
            except (RequestTimeout, RuntimeError):
                _LOG.info(
                    "[%s] Device is not active or Chromecast is not supported on this devices",
                    self.log_id,
                )
            return cast

        self._chromecast = await self._loop.run_in_executor(None, _blocking_connect)

    def _start_media_status_requests(self) -> None:
        """Request the media status periodically, unless it's already done."""
        if self._media_status_task is None or self._media_status_task.done():
            self._media_status_task = self._track(self._request_media_status_while_active())

    async def _request_media_status_while_active(self) -> None:
        """
        Request the Google Cast media status while media is playing or paused and the TV is on.

        Some apps like YouTube don't report that a video was left, they only answer it. The answer is received in
        `new_media_status`. Only the app in front is asked: a video paused in the background must not be shown again.
        """
        while True:
            await asyncio.sleep(MEDIA_STATUS_INTERVAL)
            if self._player_state == media_player.States.ON or not self._atv.is_on:
                return
            if self._chromecast is None or not self._is_cast_media_app(self._front_app):
                continue
            try:
                await asyncio.to_thread(self._send_media_status_request, self._chromecast)
            except UnsupportedNamespace:
                # The media app is no longer running
                await self._handle_media_ended()
            except Exception as ex:  # pylint: disable=broad-except
                # Not only PyChromecastError: a connection being torn down raises others. Must not end the requests.
                _LOG.debug("[%s] Cannot request the media status: %s", self.log_id, ex)

    def _send_media_status_request(self, cast: Chromecast) -> None:
        """Send a media status request. Blocking."""

        def on_answer(sent: bool, answer: dict | None) -> None:
            # Called in the pychromecast thread, after new_media_status
            if sent and answer and answer.get("type") == "MEDIA_STATUS" and answer.get("status") == []:
                # No media session. pychromecast ignores that and keeps the old status: reset it, which is also reported
                # in new_media_status.
                cast.media_controller.channel_disconnected()

        # Don't use media_controller.update_status: it launches the default media receiver on the TV if the running app
        # doesn't support media! This one raises UnsupportedNamespace instead.
        cast.media_controller.send_message_nocheck({"type": "GET_STATUS"}, callback_function=on_answer)

    def _is_cast_media_app(self, app: str) -> bool:
        """Return True if the active Google Cast media belongs to the given app, or if the app is not known (empty)."""
        return self._player_state != media_player.States.ON and (not app or self._cast_media_app == app)

    def _bind_cast_media(self, app: str) -> None:
        """
        Remember to which app Google Cast media belongs: the app in front when its session starts.

        A session started from a phone might be reported before its app comes to the front.
        """
        if apps.is_homescreen_app(app) or apps.is_standby_app(app) or (not app and self._cast_media_app):
            return
        if (
            # A TV that didn't report its app yet
            self._cast_media_app == ""
            or time.monotonic() - self._cast_media_started <= CAST_MEDIA_BINDING_GRACE
            # The app of a session that was already running in the background
            or (self._cast_session_name and self._cast_session_name == apps.get_app_name(app))
        ):
            self._cast_media_app = app

    def _start_cast_media_binding(self) -> None:
        """Start a new binding of Google Cast media to an app."""
        self._cast_media_app = None
        self._cast_media_started = time.monotonic()
        self._bind_cast_media(self._front_app)

    @staticmethod
    def _safe_cast_disconnect(cast) -> None:
        try:
            if cast.socket_client and cast.socket_client.is_alive():
                cast.disconnect(timeout=0)
        except Exception:  # pylint: disable=broad-except
            pass

    async def _handle_connection_failure(self, connect_duration: float, ex):
        self._connection_attempts += 1
        # backoff delay must deduct time spent in the connection attempt
        backoff = self._backoff() - connect_duration
        if backoff <= 0:
            backoff = 0.1
        _LOG.error(
            "[%s] Cannot connect to %s on %s, trying again in %.1fs. %s",
            self.log_id,
            self._identifier if self._identifier else self._name,
            self._atv.host,
            backoff,
            ex,
        )

        # try resolving IP address from device name if we keep failing to connect, maybe the IP address changed
        if self._connection_attempts % 10 == 0:
            _LOG.debug(
                "[%s] Start resolving IP address for %s...",
                self.log_id,
                self._identifier,
            )
            try:
                discovered = await discover.android_tvs()
                for item in discovered:
                    if item["name"] == self._name:
                        if self._atv.host != item["address"]:
                            _LOG.info(
                                "[%s] IP address of %s changed: %s",
                                self.log_id,
                                self._identifier,
                                item["address"],
                            )
                            self._atv.host = item["address"]
                            self.events.emit(
                                Events.IP_ADDRESS_CHANGED,
                                self._identifier,
                                self._atv.host,
                            )
                            break
            except Exception as e:
                # extra safety, otherwise reconnection task is dead
                _LOG.error("[%s] Discovery failed: %s", self.log_id, e)
        else:
            await asyncio.sleep(backoff)

    async def _rediscover_ip_while_disconnected(self) -> None:
        """While disconnected, periodically look for a changed IP so keep_reconnecting can pick it up."""
        try:
            await asyncio.sleep(RECONNECT_DISCOVERY_DELAY)
            while not self._has_live_connection():
                for item in await discover.android_tvs():
                    if item["name"] == self._name and item["address"] != self._atv.host:
                        _LOG.info(
                            "[%s] IP address changed: %s -> %s",
                            self.log_id,
                            self._atv.host,
                            item["address"],
                        )
                        self._atv.host = item["address"]
                        self.events.emit(Events.IP_ADDRESS_CHANGED, self._identifier, self._atv.host)
                        break
                await asyncio.sleep(RECONNECT_DISCOVERY_INTERVAL)
        except asyncio.CancelledError:  # pylint: disable=try-except-raise
            raise
        except Exception as e:  # pylint: disable=broad-except  # watcher must never kill the task tree
            _LOG.error("[%s] IP rediscovery failed: %s", self.log_id, e)

    def disconnect(self) -> None:
        """Disconnect from Android TV."""
        for task in list(self._tasks):
            task.cancel()
        self._ip_rediscovery_task = None
        self._reconnect_delay = MIN_RECONNECT_DELAY
        self._atv.disconnect()
        if self._chromecast and self._chromecast.socket_client.is_alive():
            try:
                self._chromecast.disconnect(timeout=0)
            except Exception:
                pass
        self._state = DeviceState.DISCONNECTED
        self.events.emit(Events.DISCONNECTED, self._identifier)

    # Callbacks
    async def _apply_current_app_metadata(self, current_app: str) -> dict:
        update = {}

        try:
            # Special handling for homescreen & Android TV system apps: show pre-defined icon & clear media information
            homescreen_app = apps.is_homescreen_app(current_app)
            if homescreen_app or apps.is_standby_app(current_app):
                self._clear_media_information()
                update[MediaAttr.SOURCE] = apps.IdMappings.get(current_app, current_app)
                update[MediaAttr.MEDIA_TITLE] = ""
                update[MediaAttr.MEDIA_ALBUM] = ""
                update[MediaAttr.MEDIA_ARTIST] = ""
                update[MediaAttr.MEDIA_IMAGE_URL] = self._homescreen_image
                update[MediaAttr.MEDIA_POSITION] = 0
                update[MediaAttr.MEDIA_DURATION] = 0
                update[MediaAttr.STATE] = (
                    media_player.States.ON.value if homescreen_app else media_player.States.STANDBY.value
                )
                return update

            # Track state of data sources
            offline_name = None
            offline_match = None
            external_name = None
            external_icon = None

            # Try offline ID mapping first
            if current_app in apps.IdMappings:
                offline_name = apps.IdMappings[current_app]
                self._media_app = offline_name

            # Try fuzzy offline name matching if ID mapping failed
            if not offline_name:
                for query, name in apps.NameMatching.items():
                    if query in current_app:
                        offline_match = name
                        self._media_app = name
                        break

            # Try external metadata
            metadata = (
                await get_app_metadata(current_app)
                if current_app and self._device_config.use_external_metadata
                else None
            )
            if metadata:
                if _LOG.isEnabledFor(logging.DEBUG):
                    _LOG.debug("App metadata: %s", filter_data_img_properties(metadata))
                external_name = metadata.get("name")
                external_icon = metadata.get("icon")
                if external_name:
                    self._media_app = external_name
                if external_icon:
                    self._app_image_url = external_icon

            # Determine final name/title to use
            name_to_use = offline_name or offline_match or external_name or current_app
            # TODO why set name to both source & media title fields?
            update[MediaAttr.SOURCE] = name_to_use
            if not self._media_title and not self._media_image_url:
                update[MediaAttr.MEDIA_TITLE] = name_to_use

            # Determine which icon to use
            icon_to_use = None
            if self._device_config.use_external_metadata or self._use_app_url:
                if external_icon:
                    icon_to_use = external_icon
                else:
                    icon_to_use = ""
            elif self._media_image_url:
                # TODO what's the intended logic?
                # `icon_to_use` is never used because of the inverse `if not self._media_image_url:` check below!
                icon_to_use = self._media_image_url

            update[MediaAttr.STATE] = media_player.States.PLAYING.value
            # Skip applying app icon if media image from cast is present
            if not self._media_image_url:
                if not icon_to_use:
                    update[MediaAttr.MEDIA_IMAGE_URL] = self._homescreen_image
                else:
                    update[MediaAttr.MEDIA_IMAGE_URL] = icon_to_use
        except Exception:
            _LOG.exception("[%s] Error during app metadata analysis", self.log_id)

        return update

    def _is_on_updated(self, is_on: bool) -> None:
        """Notify that the Android TV power state is updated."""
        self._track(self._handle_is_on_updated(is_on))

    async def _handle_is_on_updated(self, is_on: bool):
        _LOG.info("[%s] is on: %s", self.log_id, is_on)
        if is_on:
            await self._chromecast_connect()
            # Nothing if another app was opened in the meantime, it is already shown
            update = await self._get_app_update(self._front_app) or {}
            # Also called after a reconnect, e.g. when the Remote wakes up. Media of an app might still be playing, and
            # Google Cast only reports the state if it changed. The Remote doesn't count the position in state ON.
            update[MediaAttr.STATE] = self.current_state
            # The position might have changed: report it again with the next media status
            self._last_update_position_time = 0
        else:
            update = await self._apply_current_app_metadata(self._front_app)
            update[MediaAttr.STATE] = media_player.States.OFF.value

        self.events.emit(Events.UPDATE, self._identifier, update)

    def _current_app_updated(self, current_app: str) -> None:
        """Notify that the current app on Android TV is updated."""
        self._track(self._handle_current_app_updated(current_app))

    async def _handle_current_app_updated(self, current_app: str):
        _LOG.debug("[%s] current_app: %s", self.log_id, current_app)
        if current_app == PLACEHOLDER_APP:
            return
        self._last_app = current_app
        self._bind_cast_media(current_app)
        update = await self._get_app_update(current_app)
        if update:
            self.events.emit(Events.UPDATE, self._identifier, update)

    async def _get_app_update(self, current_app: str) -> dict | None:
        """
        Get the attributes of the app in front, with its active Google Cast media.

        Media of another app is cleared. It is shown again when its app returns.

        :return: None if another app came to the front in the meantime.
        """
        is_other_media = self._player_state != media_player.States.ON and not self._is_cast_media_app(current_app)
        if is_other_media:
            self._clear_media_information()
        update = await self._apply_current_app_metadata(current_app)
        if self._front_app != current_app:
            return None
        if is_other_media and not self._is_cast_media_app(current_app):
            update[MediaAttr.MEDIA_ALBUM] = ""
            update[MediaAttr.MEDIA_ARTIST] = ""
            update[MediaAttr.MEDIA_POSITION] = 0
            update[MediaAttr.MEDIA_DURATION] = 0
        if self._is_cast_media_app(current_app):
            update[MediaAttr.STATE] = self._player_state
            if self._cast_media_status is not None:
                update |= await self._get_media_update(self._cast_media_status, True)
                # The media might have been stopped in the background: use the position of the next status
                self._last_update_position_time = 0
        return update

    def _volume_info_updated(self, volume_info: dict[str, str | bool]) -> None:
        """Notify that the Android TV volume information is updated."""
        _LOG.debug("[%s] volume_info: %s", self.log_id, volume_info)
        self._muted = volume_info["muted"]
        update = {MediaAttr.VOLUME: volume_info["level"], MediaAttr.MUTED: self._muted}
        self.events.emit(Events.UPDATE, self._identifier, update)

    def _is_available_updated(self, is_available: bool):
        """Notify that the Android TV is ready to receive commands or is unavailable."""
        _LOG.info("[%s] is_available: %s", self.log_id, is_available)
        self._state = DeviceState.CONNECTED if is_available else DeviceState.CONNECTING
        if is_available:
            if self._ip_rediscovery_task is not None:
                self._ip_rediscovery_task.cancel()
                self._ip_rediscovery_task = None
        elif self._ip_rediscovery_task is None or self._ip_rediscovery_task.done():
            # keep_reconnecting() cannot detect a changed IP address on its own: watch for it while disconnected
            self._ip_rediscovery_task = self._track(self._rediscover_ip_while_disconnected())
        self.events.emit(Events.CONNECTED if is_available else Events.DISCONNECTED, self._identifier)

    def _update_app_list(self) -> None:
        update = {}
        source_list = []
        for app in apps.Apps:
            source_list.append(app)

        update[MediaAttr.SOURCE_LIST] = source_list
        self.events.emit(Events.UPDATE, self._identifier, update)

    async def send_media_player_command(self, cmd_id: str) -> ucapi.StatusCodes:
        """
        Send a UCR2 media-player entity command to the Android TV.

        :param cmd_id: command identifier
        :return: OK if scheduled to be sent,
                 SERVICE_UNAVAILABLE if there's no connection to the device,
                 BAD_REQUEST if the ``cmd_id`` is unknown or not supported
        """
        if not self._profile:
            _LOG.error(
                "[%s] Cannot send command %s: no device profile set",
                self.log_id,
                cmd_id,
            )
            return ucapi.StatusCodes.SERVER_ERROR

        if command := self._profile.command(cmd_id):
            return await self._send_command(command.keycode, command.action)

        _LOG.error(
            "[%s] Cannot send command, unknown or unsupported command: %s",
            self.log_id,
            cmd_id,
        )
        return ucapi.StatusCodes.BAD_REQUEST

    async def turn_on(self) -> ucapi.StatusCodes:
        """
        Send power command to AndroidTV device if device is in off-state.

        Note: there's no dedicated power-on command! Power handling based on HA integration:
        https://github.com/home-assistant/core/blob/2023.11.0/homeassistant/components/androidtv_remote/media_player.py#L115-L123
        """
        if not self.is_on:
            return await self._send_command("POWER")
        return ucapi.StatusCodes.OK

    async def turn_off(self) -> ucapi.StatusCodes:
        """
        Send power command to AndroidTV device if device is in off-state.

        Note: there's no dedicated power-off command!
        """
        if self.is_on:
            return await self._send_command("POWER")
        return ucapi.StatusCodes.OK

    async def select_source(self, source: str) -> ucapi.StatusCodes:
        """
        Select a given source, either a pre-defined app, input or by app-link/id.

        :param source: the friendly source name or an app-link / id
        """
        if source in apps.Apps:
            return await self._launch_app(apps.Apps[source]["url"])
        if source in inputs.KeyCode:
            return await self._switch_input(source)

        return await self._launch_app(source)

    @async_handle_atvlib_errors
    async def _send_command(self, keycode: int | str, action: KeyPress = KeyPress.SHORT) -> ucapi.StatusCodes:
        """
        Send a key press to Android TV.

        This does not block; it buffers the data and arranges for it to be
        sent out asynchronously.

         Error handling is performed in the ``async_handle_atvlib_errors`` wrapper with the following return codes:

         - SERVICE_UNAVAILABLE if there's no connection to the device,
         - BAD_REQUEST if the ``keycode`` is unknown
         - CONFLICT if the connection is not authenticated and requires re-pairing

        :param keycode: int (e.g. 26) or str (e.g. "KEYCODE_POWER" or just "POWER")
                         from the enum RemoteKeyCode in remotemessage.proto. See
                         https://github.com/tronikos/androidtvremote2/blob/v0.0.14/src/androidtvremote2/remotemessage.proto#L90
        :param action: key press action type, default = short press
        :return: OK if scheduled to be sent, other error code in case of an error

        """  # noqa
        if action in (KeyPress.LONG, KeyPress.BEGIN):
            direction = "START_LONG"
        elif action == KeyPress.END:
            direction = "END_LONG"
        else:
            direction = "SHORT"

        self._atv.send_key_command(keycode, direction)

        if action == KeyPress.DOUBLE_CLICK:
            self._atv.send_key_command(keycode, direction)
        elif action == KeyPress.LONG:
            await asyncio.sleep(LONG_PRESS_DELAY)
            self._atv.send_key_command(keycode, "END_LONG")

        return ucapi.StatusCodes.OK

    @async_handle_atvlib_errors
    async def _launch_app(self, app: str) -> ucapi.StatusCodes:
        """Launch an app on Android TV."""
        self._atv.send_launch_app_command(app)
        return ucapi.StatusCodes.OK

    async def _switch_input(self, source: str) -> ucapi.StatusCodes:
        """
        TEST FUNCTION: Send a KEYCODE_TV_INPUT_* key.

        Uses the inputs.py mappings to map from an input name to a KEYCODE_TV_* key.
        """
        if source in inputs.KeyCode:
            return await self._send_command(inputs.KeyCode[source])
        return ucapi.StatusCodes.BAD_REQUEST

    def new_connection_status(self, status: ConnectionStatus) -> None:
        """Receive new connection status event from Google cast (ConnectionStatusListener)."""
        _LOG.info("[%s] Received Chromecast connection status : %s", self.log_id, status)

    def new_media_status(self, status: MediaStatus) -> None:
        """Receive new media status event from Google cast (MediaStatusListener)."""
        if not self._loop or not self._loop.is_running():
            _LOG.warning("[%s] No running event loop for handling new media status", self.log_id)
            return

        try:
            asyncio.run_coroutine_threadsafe(self._handle_new_media_status(status), self._loop)
        except Exception as e:
            _LOG.error("[%s] Failed to schedule media status handler: %s", self.log_id, e)

    async def _handle_new_media_status(self, status: MediaStatus):
        state = self._player_state
        if status.player_state:
            state = GOOGLE_CAST_MEDIA_STATES_MAP.get(status.player_state, media_player.States.PLAYING)
        if state == media_player.States.PLAYING and status.playback_rate == 0:
            # YouTube is "playing" with rate 0 after a seek until the video is loaded, but the Remote continues counting
            state = media_player.States.BUFFERING
        state_changed = state != self._player_state

        if state == media_player.States.ON:
            # The status of ended media still contains the old media information
            await self._handle_media_ended()
            return

        if state_changed:
            # PLAYING, PAUSED, BUFFERING
            is_new = self._player_state == media_player.States.ON
            self._player_state = state
            if not self._cast_media_app or (is_new and (self._cast_session_id is None or not self._cast_media_seen)):
                # The app is not known yet, e.g. the session was reported while the home screen was in front. Or the
                # session just started: its app might have needed longer to come to the front.
                self._start_cast_media_binding()
        self._cast_media_seen = True
        self._cast_media_status = status
        self._start_media_status_requests()

        if not self._is_cast_media_app(self._front_app):
            # Another app is in front, or the home screen
            return
        update = await self._get_media_update(status, state_changed)
        if state_changed:
            update[MediaAttr.STATE] = self._player_state

        if update and self._is_cast_media_app(self._front_app):
            if _LOG.isEnabledFor(logging.DEBUG):
                _LOG.debug(
                    "[%s] Update remote with Chromecast info : %s", self.log_id, filter_data_img_properties(update)
                )

            self.events.emit(Events.UPDATE, self._identifier, update)

    async def _get_media_update(self, status: MediaStatus, with_position: bool) -> dict:
        """
        Get the changed media attributes of a Google Cast media status.

        :param with_position: always include the position, otherwise only every 30 seconds.
        """
        update = {}

        if status.album_name != self._media_album:
            self._media_album = status.album_name
            # an empty string is required to clear the information in the integration-API!
            # None translates to null in JSON, which means "no update" in the UI.
            update[MediaAttr.MEDIA_ALBUM] = self._media_album or ""

        if status.artist != self._media_artist:
            self._media_artist = status.artist
            update[MediaAttr.MEDIA_ARTIST] = self._media_artist or ""

        if status.title != self._media_title:
            current_title = self.media_title
            self._media_title = status.title
            if current_title != self.media_title:
                _LOG.debug("[%s] Chromecast Media info updated : %s", self.log_id, status)
                update[MediaAttr.MEDIA_TITLE] = self.media_title or ""

        duration = int(status.duration) if status.duration else 0
        # The status might have been received a while ago, if its app was not in front
        current_time = int(status.adjusted_current_time or 0)
        if duration > 0:  # -1 for some live streams
            current_time = min(current_time, duration)
        changed_duration = False

        if duration != self._media_duration:
            self._media_duration = duration
            update[MediaAttr.MEDIA_DURATION] = self._media_duration
            changed_duration = True

        # Update position every 30 seconds, and with every state change: the Remote only counts while playing
        if (
            changed_duration
            or with_position
            or (current_time != self._media_position and self._last_update_position_time + 30 < time.time())
        ):
            self._media_position = current_time
            update[MediaAttr.MEDIA_POSITION] = self._media_position
            update[MediaAttr.MEDIA_DURATION] = self._media_duration
            self._last_update_position_time = time.time()

        if (
            status.metadata_type
            and GOOGLE_CAST_MEDIA_TYPES_MAP.get(status.metadata_type, MediaContentType.VIDEO) != self._media_type
        ):
            self._media_type = GOOGLE_CAST_MEDIA_TYPES_MAP.get(status.metadata_type, MediaContentType.VIDEO)
            update[MediaAttr.MEDIA_TYPE] = self._media_type

        if status.images and len(status.images) > 0:
            if status.images[0].url != self._media_image_url:
                self._media_image_url = status.images[0].url
                update[MediaAttr.MEDIA_IMAGE_URL] = self._media_image_url
                # Reformat the media image URL if necessary (image size parameters)
                update[MediaAttr.MEDIA_IMAGE_URL] = get_resized_image_url(self._media_image_url)
            self._use_app_url = False
        else:
            self._media_image_url = None
            if self._device_config.use_external_metadata:
                self._use_app_url = True
                if self._app_image_url:
                    update[MediaAttr.MEDIA_IMAGE_URL] = await encode_icon_to_data_uri(self._app_image_url)

        return update

    async def _handle_media_ended(self) -> None:
        """Clear the media information and show the current app, if media was active."""
        if self._player_state == media_player.States.ON:
            return
        current_app = self._front_app
        is_shown = self._is_cast_media_app(current_app)
        self._player_state = media_player.States.ON
        self._cast_media_status = None
        self._clear_media_information()
        if not is_shown:
            # Media of an app in the background
            return
        update = {}
        if current_app:
            update = await self._apply_current_app_metadata(current_app)
            if self._player_state != media_player.States.ON:
                # new media started in the meantime
                return
            if self._front_app != current_app:
                # another app was opened in the meantime and is already shown
                update = {}
        else:
            update[MediaAttr.MEDIA_TITLE] = self.media_title or ""
            update[MediaAttr.MEDIA_IMAGE_URL] = self._homescreen_image
        if self._atv.is_on is False:
            update[MediaAttr.STATE] = media_player.States.OFF.value
        elif update.get(MediaAttr.STATE) == media_player.States.PLAYING.value or not current_app:
            update[MediaAttr.STATE] = media_player.States.ON.value
        update[MediaAttr.MEDIA_ALBUM] = ""
        update[MediaAttr.MEDIA_ARTIST] = ""
        update[MediaAttr.MEDIA_POSITION] = 0
        update[MediaAttr.MEDIA_DURATION] = 0
        _LOG.debug("[%s] Google Cast media ended", self.log_id)
        self.events.emit(Events.UPDATE, self._identifier, update)

    def load_media_failed(self, queue_item_id: int, error_code: int) -> None:
        """Receive new media failed event from Google cast (MediaStatusListener)."""

    def new_cast_status(self, status: CastStatus) -> None:
        """Receive new cast event from Google cast (CastStatusListener)."""
        _LOG.debug("[%s] Received Chromecast cast status : %s", self.log_id, status)

        if not self._loop or not self._loop.is_running():
            _LOG.warning("[%s] No running event loop for cast status", self.log_id)
            return

        try:
            asyncio.run_coroutine_threadsafe(self._handle_new_cast_status(status), self._loop)
        except Exception as e:
            _LOG.error("[%s] Failed to schedule cast status handler: %s", self.log_id, e)

    async def _handle_new_cast_status(self, status: CastStatus):
        if status.session_id != self._cast_session_id:
            self._cast_session_id = status.session_id
            self._cast_session_name = status.display_name
            self._cast_media_seen = False
            self._start_cast_media_binding()
        if self._front_app and self._front_app != self._cast_media_app:
            # An app in the background, e.g. reported again with a volume change
            return

        current_title = self.media_title
        if status.display_name:
            self._media_app = status.display_name

        if current_title != self.media_title:
            update = {MediaAttr.MEDIA_TITLE: self.media_title}
            _LOG.debug("[%s] Update remote with Chromecast info : %s", self.log_id, update)
            self.events.emit(Events.UPDATE, self._identifier, update)

    def _clear_media_information(self):
        self._media_title = ""
        self._media_album = ""
        self._media_artist = ""
        self._media_position = 0
        self._media_duration = 0
        self._last_update_position_time = 0
        self._media_type = None
        self._media_image_url = ""

    async def media_seek(self, position: float) -> ucapi.StatusCodes:
        """Seek the media at the given position using Google Cast."""
        try:
            if self._chromecast is None:
                return ucapi.StatusCodes.SERVICE_UNAVAILABLE
            self._chromecast.media_controller.seek(position, timeout=CONNECTION_TIMEOUT)
            return ucapi.StatusCodes.OK
        except Exception as ex:
            _LOG.error("[%s] Chromecast error seeking command : %s", self.log_id, ex)
        return ucapi.StatusCodes.SERVER_ERROR

    async def volume_up(self) -> ucapi.StatusCodes:
        """Change volume up. Use Google Cast volume control if enabled, otherwise use Android TV volume control."""
        if self.device_config.use_chromecast and self.device_config.use_chromecast_volume and self._chromecast:
            # if chromecast is not connected, use default volume control. Google cast sometimes disconnects!
            try:
                _LOG.debug(
                    "[%s] Volume up : current %.2f + step %s",
                    self.log_id,
                    self._chromecast.status.volume_level,
                    self._device_config.volume_step / 100,
                )
                self._chromecast.volume_up(delta=float(self._device_config.volume_step / 100))
                return ucapi.StatusCodes.OK
            except PyChromecastError as ex:
                _LOG.error("[%s] Chromecast error sending command : %s", self.log_id, ex)
                return ucapi.StatusCodes.SERVER_ERROR
        return await self.send_media_player_command(media_player.Commands.VOLUME_UP)

    async def volume_down(self) -> ucapi.StatusCodes:
        """Change volume down. Use Google Cast volume control if enabled, otherwise use Android TV volume control."""
        if self.device_config.use_chromecast and self.device_config.use_chromecast_volume and self._chromecast:
            # if chromecast is not connected, use default volume control. Google cast sometimes disconnects!
            try:
                _LOG.debug(
                    "[%s] Volume down : current %.2f - step %s",
                    self.log_id,
                    self._chromecast.status.volume_level,
                    self._device_config.volume_step / 100,
                )
                self._chromecast.volume_down(delta=float(self._device_config.volume_step / 100))
                return ucapi.StatusCodes.OK
            except PyChromecastError as ex:
                _LOG.error("[%s] Chromecast error sending command : %s", self.log_id, ex)
                return ucapi.StatusCodes.SERVER_ERROR
        return await self.send_media_player_command(media_player.Commands.VOLUME_DOWN)

    async def volume_mute_toggle(self) -> ucapi.StatusCodes:
        """Mute toggle. Use Google Cast volume control if enabled, otherwise use Android TV volume control."""
        if self.device_config.use_chromecast and self.device_config.use_chromecast_volume and self._chromecast:
            try:
                self._muted = not self._muted
                _LOG.debug("[%s] Mute toggle : %s", self.log_id, self._muted)
                self._chromecast.set_volume_muted(self._muted)
                return ucapi.StatusCodes.OK
            except PyChromecastError as ex:
                _LOG.error("[%s] Chromecast error sending command : %s", self.log_id, ex)
                return ucapi.StatusCodes.SERVER_ERROR
        return await self.send_media_player_command(media_player.Commands.MUTE_TOGGLE)

    async def volume_set(self, volume: int | None) -> ucapi.StatusCodes:
        """Set volume using Google Cast."""
        if self._chromecast is None:
            return ucapi.StatusCodes.SERVICE_UNAVAILABLE
        if volume is None or volume < 0 or volume > 100:
            return ucapi.StatusCodes.BAD_REQUEST
        try:
            _LOG.debug("[%s] Set volume : %.2f", self.log_id, float(volume) / 100)
            self._chromecast.set_volume(float(volume) / 100)
            return ucapi.StatusCodes.OK
        except PyChromecastError as ex:
            _LOG.error("[%s] Chromecast error sending command : %s", self.log_id, ex)
        return ucapi.StatusCodes.SERVER_ERROR

    async def start_voice(self) -> VoiceStream:
        """Start a streaming voice session.

        A ``VoiceStream`` session wrapper is returned if the voice session can be established
        within the given timeout. The session needs to be closed with ``end()`` (or through the
        asynchronous context manager) before a new session is started.

        :raises ConnectionClosed: if Android TV device is disconnected.
        :raises asyncio.TimeoutError: if the device does not begin voice in time, or a voice
                                      session is already in progress.
        """
        return await self._atv.start_voice()
