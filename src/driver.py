#!/usr/bin/env python3
"""
This module implements a Remote Two integration driver for Android TV devices.

:copyright: (c) 2023-2024 by Unfolded Circle ApS.
:license: Mozilla Public License Version 2.0, see LICENSE for more details.
"""

import asyncio
import logging
import os
import sys
from typing import Any

import certifi
import ucapi
from ucapi.media_player import Attributes as MediaAttr
from ucapi.media_player import States as MediaState

import config
import media_player
import setup_flow
import tv
import voice_command
from profiles import DeviceProfile, Profile
from util import filter_data_img_properties
from voice_command import on_voice_stream

_LOG = logging.getLogger("driver")  # avoid having __main__ in log messages
# Python's ssl module only finds root certificates where the bundled OpenSSL looks for them, which might not exist on
# the Remote. Point it to certifi's bundle, unless set externally. Required for the Google Play metadata lookup.
os.environ.setdefault("SSL_CERT_FILE", certifi.where())
if sys.platform == "win32":
    asyncio.set_event_loop_policy(asyncio.WindowsSelectorEventLoopPolicy())
_LOOP = asyncio.new_event_loop()
asyncio.set_event_loop(_LOOP)

# Global variables
api = ucapi.IntegrationAPI(_LOOP)
_configured_android_tvs: dict[str, tv.AndroidTv] = {}
device_profile = DeviceProfile()


def _log_task_result(task: asyncio.Task) -> None:
    """Log the exception of a finished background task, if any."""
    if not task.cancelled() and task.exception() is not None:
        _LOG.error("Background task failed: %s", task.exception())


@api.listens_to(ucapi.Events.CONNECT)
async def on_connect():
    """When the UCR2 connects, all configured Android TV devices are getting connected."""
    _LOG.debug("Client connect command: connecting device(s)")
    await api.set_device_state(ucapi.DeviceStates.CONNECTED)  # just to make sure the device state is set
    for atv in _configured_android_tvs.values():
        # start background task
        task = _LOOP.create_task(atv.connect())
        task.add_done_callback(_log_task_result)


@api.listens_to(ucapi.Events.DISCONNECT)
async def on_disconnect():
    """When the UCR2 disconnects, all configured Android TV devices are disconnected."""
    _LOG.debug("Client disconnect command: disconnecting device(s)")
    for atv in _configured_android_tvs.values():
        atv.disconnect()


@api.listens_to(ucapi.Events.ENTER_STANDBY)
async def on_standby():
    """
    Enter standby notification.

    Disconnect every Android TV instances.
    """
    _LOG.debug("Enter standby event: disconnecting device(s)")
    for configured in _configured_android_tvs.values():
        configured.disconnect()


@api.listens_to(ucapi.Events.EXIT_STANDBY)
async def on_exit_standby():
    """
    Exit standby notification.

    Connect all Android TV instances.
    """
    _LOG.debug("Exit standby event: connecting device(s)")
    for configured in _configured_android_tvs.values():
        # start background task
        task = _LOOP.create_task(configured.connect())
        task.add_done_callback(_log_task_result)


@api.listens_to(ucapi.Events.SUBSCRIBE_ENTITIES)
async def on_subscribe_entities(entity_ids) -> None:
    """
    Subscribe to given entities.

    :param entity_ids: entity identifiers.
    """
    _LOG.debug("Subscribe entities event: %s", entity_ids)
    for entity_id in entity_ids:
        device_id = config.device_from_entity_id(entity_id)
        if device_id in _configured_android_tvs:
            atv = _configured_android_tvs[device_id]
            if atv.is_on is None:
                state = MediaState.UNAVAILABLE  # device is not connected
            else:
                state = MediaState.ON if atv.is_on else MediaState.OFF
                if atv.is_on and entity_id == device_id:
                    # media-player: media might be playing, and no update follows if the device is already connected
                    state = atv.current_state

            # Even though it's a MediaPlayer state enum, the states are valid for all our entity types
            api.configured_entities.update_attributes(entity_id, {MediaAttr.STATE: state})

            task = _LOOP.create_task(atv.connect())
            task.add_done_callback(_log_task_result)
            continue

        device = config.devices.get(device_id)
        if device:
            _add_configured_android_tv(device)
        else:
            _LOG.error("Failed to subscribe entity %s: no Android TV instance found", entity_id)


@api.listens_to(ucapi.Events.UNSUBSCRIBE_ENTITIES)
async def on_unsubscribe_entities(entity_ids) -> None:
    """On unsubscribe, we disconnect the devices and remove listeners for events."""
    _LOG.debug("Unsubscribe entities event: %s", entity_ids)
    devices_to_remove = set()
    for entity_id in entity_ids:
        device_id = config.device_from_entity_id(entity_id)
        if device_id is None:
            continue
        devices_to_remove.add(device_id)

    # Keep devices that are used by other configured entities not in this list
    for entity in api.configured_entities.get_all():
        entity_id = entity.get("entity_id", "")
        if entity_id in entity_ids:
            continue
        device_id = config.device_from_entity_id(entity_id)
        if device_id is None:
            continue
        if device_id in devices_to_remove:
            devices_to_remove.remove(device_id)

    for device_id in devices_to_remove:
        if device_id in _configured_android_tvs:
            _configured_android_tvs[device_id].disconnect()
            _configured_android_tvs[device_id].events.remove_all_listeners()


async def handle_connected(identifier: str):
    """Handle Android TV connection."""
    if identifier not in _configured_android_tvs:
        _LOG.warning("Device %s is not configured", identifier)
        return

    device_cfg = config.devices.get(identifier)
    _LOG.debug("[%s] device connected", device_cfg.name if device_cfg else identifier)

    for entity in _configured_entities_from_device(identifier):
        # Even though it's a MediaPlayer state enum, the states are valid for all our entity types.
        # Only change the state to unknown if the current state is unavailable.
        # After connection there will be one or multiple state updates with the current state.
        if entity.attributes[MediaAttr.STATE] == MediaState.UNAVAILABLE:
            api.configured_entities.update_attributes(entity.id, {MediaAttr.STATE: MediaState.UNKNOWN})

        if device_cfg and device_cfg.auth_error:
            device_cfg.auth_error = False
            config.devices.update(device_cfg)

        await api.set_device_state(ucapi.DeviceStates.CONNECTED)  # just to make sure the device state is set


async def handle_disconnected(identifier: str):
    """Handle Android TV disconnection."""
    for entity_id in _configured_entity_ids_from_device(identifier):
        # Even though it's a MediaPlayer state enum, the states are valid for all our entity types.
        api.configured_entities.update_attributes(entity_id, {MediaAttr.STATE: MediaState.UNAVAILABLE})

    if _LOG.isEnabledFor(logging.DEBUG):
        device_cfg = config.devices.get(identifier)
        _LOG.debug("[%s] device disconnected", device_cfg.name if device_cfg else identifier)


async def handle_authentication_error(identifier: str):
    """Set entities of Android TV to state UNAVAILABLE if authentication error occurred."""
    _LOG.warning("[%s] Authentication error occurred", identifier)
    device_cfg = config.devices.get(identifier)
    if device_cfg and not device_cfg.auth_error:
        device_cfg.auth_error = True
        config.devices.update(device_cfg)

    for entity_id in _configured_entity_ids_from_device(identifier):
        api.configured_entities.update_attributes(entity_id, {MediaAttr.STATE: MediaState.UNAVAILABLE})


async def handle_android_tv_address_change(atv_id: str, address: str) -> None:
    """Update device configuration with changed IP address."""
    device_cfg = config.devices.get(atv_id)
    if device_cfg and device_cfg.address != address:
        _LOG.info("[%s] Updating IP address of configured device: %s", atv_id, address)
        device_cfg.address = address
        config.devices.update(device_cfg)


async def handle_android_tv_update(atv_id: str, update: dict[str, Any]) -> None:
    """
    Update attributes of configured media-player entity if AndroidTV properties changed.

    :param atv_id: AndroidTV identifier
    :param update: dictionary containing the updated properties
    """
    if _LOG.isEnabledFor(logging.DEBUG):
        device_cfg = config.devices.get(atv_id)
        _LOG.debug(
            "[%s] device update: %s", device_cfg.name if device_cfg else atv_id, filter_data_img_properties(update)
        )

    for configured_entity in _configured_entities_from_device(atv_id):
        if isinstance(
            configured_entity,
            (
                media_player.AndroidTVMediaPlayer,
                # remote.AndroidTVRemote,
                voice_command.VoiceCommand,
            ),
        ):
            attributes = configured_entity.filter_changed_attributes(update)

            if attributes:
                api.configured_entities.update_attributes(configured_entity.id, attributes)


def _entities_from_device_id(device_id: str) -> list[str]:
    """
    Return all associated entity identifiers of the given device.

    :param device_id: the device identifier
    :return: list of entity identifiers
    """
    return [
        f"{device_id}",  # media-player entity: keep the old identifier for backwards compatibility
        # , f"remote.{device_id}"
        f"voice_assistant.{device_id}",
    ]


def _configured_entities_from_device(device_id: str) -> list[ucapi.Entity]:
    """
    Return all configured entities of the given device.

    :param device_id: the device identifier
    :return: list of configured entities
    """
    entities = []
    for entity_id in _entities_from_device_id(device_id):
        configured_entity = api.configured_entities.get(entity_id)
        if configured_entity:
            entities.append(configured_entity)
    return entities


def _configured_entity_ids_from_device(device_id: str) -> list[str]:
    """
    Return all configured entity identifiers of the given device.

    :param device_id: the device identifier
    :return: list of entity identifiers
    """
    ids = []
    for entity_id in _entities_from_device_id(device_id):
        if api.configured_entities.contains(entity_id):
            ids.append(entity_id)
    return ids


# TODO what is with the connect parameter?
def _add_configured_android_tv(device_config: config.AtvDevice, connect: bool = True) -> None:
    profile = device_profile.match(device_config.manufacturer, device_config.model, device_config.use_chromecast)

    # the device should not yet be configured, but better be safe
    if device_config.id in _configured_android_tvs:
        android_tv = _configured_android_tvs[device_config.id]
        android_tv.disconnect()
    else:
        android_tv = tv.AndroidTv(
            certfile=config.devices.certfile(device_config.id),
            keyfile=config.devices.keyfile(device_config.id),
            device_config=device_config,
            profile=profile,
            loop=_LOOP,
        )
        android_tv.events.on(tv.Events.CONNECTED, handle_connected)
        android_tv.events.on(tv.Events.DISCONNECTED, handle_disconnected)
        android_tv.events.on(tv.Events.AUTH_ERROR, handle_authentication_error)
        android_tv.events.on(tv.Events.UPDATE, handle_android_tv_update)
        android_tv.events.on(tv.Events.IP_ADDRESS_CHANGED, handle_android_tv_address_change)

        _configured_android_tvs[device_config.id] = android_tv
        _LOG.info(
            "[%s] Configured Android TV device %s with profile and features : %s %s %s",
            device_config.name,
            device_config.id,
            profile.manufacturer,
            profile.model,
            profile.features,
        )

    async def start_connection():
        if await android_tv.init():
            await android_tv.connect()

    if connect:
        # start background task
        task = _LOOP.create_task(start_connection())
        task.add_done_callback(_log_task_result)

    _register_available_entities(device_config, android_tv, profile)


def _register_available_entities(device_config: config.AtvDevice, device: tv.AndroidTv, profile: Profile) -> None:
    """
    Create entities for given Android TV device and register them as available entities.

    :param device_config: Android TV configuration
    :param device: Android TV instance
    :profile: device profile
    """
    entities: list[ucapi.Entity] = [
        media_player.AndroidTVMediaPlayer(device_config, device, profile),
        # remote.AndroidTVRemote(device_config, device, profile),
    ]

    # At startup, the device is not connected and is_voice_enabled is always None.
    if device.is_voice_enabled is not False and device_config.use_voice:
        entities.append(voice_command.VoiceCommand(device, api=api))
    else:
        _LOG.info("Voice command not enabled for device: %s", device_config.name)

    for entity in entities:
        if api.available_entities.contains(entity.id):
            api.available_entities.remove(entity.id)
        api.available_entities.add(entity)


def on_device_added(device: config.AtvDevice) -> None:
    """Handle a newly added device in the configuration."""
    _LOG.debug("New device added: %s", device)
    _add_configured_android_tv(device, connect=False)


def on_device_removed(device: config.AtvDevice | None) -> None:
    """Handle a removed device in the configuration."""
    if device is None:
        _LOG.debug("Configuration cleared, disconnecting & removing all configured Android TV instances")
        for atv in _configured_android_tvs.values():
            atv.disconnect()
            atv.events.remove_all_listeners()
        _configured_android_tvs.clear()
        api.configured_entities.clear()
        api.available_entities.clear()
    else:
        if device.id in _configured_android_tvs:
            _LOG.debug("Disconnecting from removed Android TV %s", device.id)
            atv = _configured_android_tvs.pop(device.id, None)
            if atv is not None:
                atv.disconnect()
                atv.events.remove_all_listeners()
            for entity_id in _entities_from_device_id(device.id):
                api.configured_entities.remove(entity_id)
                api.available_entities.remove(entity_id)


class JournaldFormatter(logging.Formatter):
    """Formatter for journald. Prefixes messages with priority level."""

    def format(self, record):
        """Format the log record with journald priority prefix."""
        # mapping of logging levels to journald priority levels
        # https://www.freedesktop.org/software/systemd/man/latest/sd-daemon.html#syslog-compatible-log-levels
        # Note: DEBUG app messages are logged with priority 6 (info) and INFO with priority 5 (notice)
        # This is a workaround until the log subsystem on the Remote is updated to support debug levels.
        priority = {
            logging.DEBUG: "<6>",  # SD_INFO
            logging.INFO: "<5>",  # SD_NOTICE
            logging.WARNING: "<4>",
            logging.ERROR: "<3>",
            logging.CRITICAL: "<2>",
        }.get(record.levelno, "<6>")
        return f"{priority}{record.name}: {record.getMessage()}"


async def main():
    """Start the Remote Two/3 integration driver."""
    if os.getenv("INVOCATION_ID"):
        # when running under systemd: timestamps are added by the journal
        # and we use a custom formatter for journald priority levels
        handler = logging.StreamHandler()
        handler.setFormatter(JournaldFormatter())
        logging.basicConfig(handlers=[handler])
    else:
        logging.basicConfig(
            format="%(asctime)s.%(msecs)03d %(levelname)-5s %(name)s.%(funcName)s: %(message)s",
            datefmt="%Y-%m-%d %H:%M:%S",
        )

    level = os.getenv("UC_LOG_LEVEL", "DEBUG").upper()
    logging.getLogger("tv").setLevel(level)
    logging.getLogger("driver").setLevel(level)
    logging.getLogger("config").setLevel(level)
    logging.getLogger("discover").setLevel(level)
    logging.getLogger("profiles").setLevel(level)
    logging.getLogger("setup_flow").setLevel(level)
    logging.getLogger("voice_command").setLevel(level)
    logging.getLogger("androidtvremote2").setLevel(level)
    logging.getLogger("external_metadata").setLevel(level)
    # logging.getLogger("pychromecast").setLevel(level)

    profile_path = os.path.join(api.config_dir_path, "profiles")
    device_profile.load(profile_path)

    # load paired devices
    config.devices = config.Devices(api.config_dir_path, on_device_added, on_device_removed)
    # best effort migration (if required): network might not be available during startup
    if config.devices.migration_required():
        await config.devices.migrate()
    # and register them as available devices.
    for device in config.devices.all():
        _add_configured_android_tv(device, connect=False)

    api.set_voice_stream_handler(on_voice_stream)
    await api.init("driver.json", setup_flow.driver_setup_handler)


if __name__ == "__main__":
    _LOOP.run_until_complete(main())
    _LOOP.run_forever()
