/*
 * The layout check of Gui.Sdl (docs/design/21-gui-input-audio.md §2.3,
 * §8.2, FEAT-0335).
 *
 * Gui.Sdl.Decode reads SDL3's events at fixed byte offsets, and Gui and
 * Gui.Sdl.Sys pass SDL3's numbers on unchanged. This file checks each of
 * those numbers against the real SDL3 headers at compile time: the cross
 * builds compile it for each target, and a wrong
 * number is a compile error naming the CirkaLang constant.
 *
 * Each check has one form, which the test
 * `gui_sdl_layout_check_matches_the_library` (tests/cirkalang.rs) parses:
 *
 *     CHECK(<C expression>, <decimal number>, "<Module>.<name>");
 *
 * The number must be the value of `fn <name>() -> Int { <number> }` in the
 * CirkaLang module, and every constant of Gui.Sdl.Decode and Gui.Sdl.Sys
 * and every key, modifier, button, pad and axis constant of Gui has a
 * check. Nothing else uses this file: the driver does not compile C files
 * of the library.
 */
#include <stddef.h>

#include <SDL3/SDL.h>

#define CHECK(expr, value, name) _Static_assert((expr) == (value), name)

/* The size of a field of a structure. */
#define FIELD_SIZE(type, field) sizeof(((type *)0)->field)

/* ---- Gui.Sdl.Decode: the layout of SDL_Event ---- */
CHECK(sizeof(SDL_Event), 128, "Gui.Sdl.Decode.eventSize");
CHECK(offsetof(SDL_CommonEvent, type), 0, "Gui.Sdl.Decode.typeOffset");
CHECK(FIELD_SIZE(SDL_CommonEvent, type), 4, "Gui.Sdl.Decode.typeSize");
CHECK(offsetof(SDL_Event, type), 0, "Gui.Sdl.Decode.typeOffset");
CHECK(FIELD_SIZE(SDL_Event, type), 4, "Gui.Sdl.Decode.typeSize");
CHECK(sizeof(float), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_KeyboardEvent, scancode), 24, "Gui.Sdl.Decode.keyScancodeOffset");
CHECK(FIELD_SIZE(SDL_KeyboardEvent, scancode), 4, "Gui.Sdl.Decode.keyScancodeSize");
CHECK(offsetof(SDL_KeyboardEvent, key), 28, "Gui.Sdl.Decode.keyKeyOffset");
CHECK(FIELD_SIZE(SDL_KeyboardEvent, key), 4, "Gui.Sdl.Decode.keyKeySize");
CHECK(offsetof(SDL_KeyboardEvent, mod), 32, "Gui.Sdl.Decode.keyModOffset");
CHECK(FIELD_SIZE(SDL_KeyboardEvent, mod), 2, "Gui.Sdl.Decode.keyModSize");
CHECK(offsetof(SDL_KeyboardEvent, repeat), 37, "Gui.Sdl.Decode.keyRepeatOffset");
CHECK(FIELD_SIZE(SDL_KeyboardEvent, repeat), 1, "Gui.Sdl.Decode.keyRepeatSize");
CHECK(offsetof(SDL_TextInputEvent, text), 24, "Gui.Sdl.Decode.textTextOffset");
CHECK(FIELD_SIZE(SDL_TextInputEvent, text), 8, "Gui.Sdl.Decode.textTextSize");
CHECK(offsetof(SDL_MouseMotionEvent, x), 28, "Gui.Sdl.Decode.motionXOffset");
CHECK(FIELD_SIZE(SDL_MouseMotionEvent, x), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseMotionEvent, y), 32, "Gui.Sdl.Decode.motionYOffset");
CHECK(FIELD_SIZE(SDL_MouseMotionEvent, y), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseMotionEvent, xrel), 36, "Gui.Sdl.Decode.motionXrelOffset");
CHECK(FIELD_SIZE(SDL_MouseMotionEvent, xrel), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseMotionEvent, yrel), 40, "Gui.Sdl.Decode.motionYrelOffset");
CHECK(FIELD_SIZE(SDL_MouseMotionEvent, yrel), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseButtonEvent, button), 24, "Gui.Sdl.Decode.buttonButtonOffset");
CHECK(FIELD_SIZE(SDL_MouseButtonEvent, button), 1, "Gui.Sdl.Decode.buttonButtonSize");
CHECK(offsetof(SDL_MouseButtonEvent, x), 28, "Gui.Sdl.Decode.buttonXOffset");
CHECK(FIELD_SIZE(SDL_MouseButtonEvent, x), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseButtonEvent, y), 32, "Gui.Sdl.Decode.buttonYOffset");
CHECK(FIELD_SIZE(SDL_MouseButtonEvent, y), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseWheelEvent, x), 24, "Gui.Sdl.Decode.wheelXOffset");
CHECK(FIELD_SIZE(SDL_MouseWheelEvent, x), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseWheelEvent, y), 28, "Gui.Sdl.Decode.wheelYOffset");
CHECK(FIELD_SIZE(SDL_MouseWheelEvent, y), 4, "Gui.Sdl.Decode.floatSize");
CHECK(offsetof(SDL_MouseWheelEvent, direction), 32, "Gui.Sdl.Decode.wheelDirectionOffset");
CHECK(FIELD_SIZE(SDL_MouseWheelEvent, direction), 4, "Gui.Sdl.Decode.wheelDirectionSize");
CHECK(SDL_MOUSEWHEEL_FLIPPED, 1, "Gui.Sdl.Decode.wheelFlipped");
CHECK(offsetof(SDL_GamepadDeviceEvent, which), 16, "Gui.Sdl.Decode.padWhichOffset");
CHECK(FIELD_SIZE(SDL_GamepadDeviceEvent, which), 4, "Gui.Sdl.Decode.padWhichSize");
CHECK(offsetof(SDL_GamepadButtonEvent, which), 16, "Gui.Sdl.Decode.padWhichOffset");
CHECK(FIELD_SIZE(SDL_GamepadButtonEvent, which), 4, "Gui.Sdl.Decode.padWhichSize");
CHECK(offsetof(SDL_GamepadAxisEvent, which), 16, "Gui.Sdl.Decode.padWhichOffset");
CHECK(FIELD_SIZE(SDL_GamepadAxisEvent, which), 4, "Gui.Sdl.Decode.padWhichSize");
CHECK(offsetof(SDL_GamepadButtonEvent, button), 20, "Gui.Sdl.Decode.padButtonOffset");
CHECK(FIELD_SIZE(SDL_GamepadButtonEvent, button), 1, "Gui.Sdl.Decode.padButtonSize");
CHECK(offsetof(SDL_GamepadAxisEvent, axis), 20, "Gui.Sdl.Decode.padAxisOffset");
CHECK(FIELD_SIZE(SDL_GamepadAxisEvent, axis), 1, "Gui.Sdl.Decode.padAxisSize");
CHECK(offsetof(SDL_GamepadAxisEvent, value), 24, "Gui.Sdl.Decode.padValueOffset");
CHECK(FIELD_SIZE(SDL_GamepadAxisEvent, value), 2, "Gui.Sdl.Decode.padValueSize");
CHECK(offsetof(SDL_WindowEvent, data1), 20, "Gui.Sdl.Decode.windowData1Offset");
CHECK(FIELD_SIZE(SDL_WindowEvent, data1), 4, "Gui.Sdl.Decode.windowDataSize");
CHECK(offsetof(SDL_WindowEvent, data2), 24, "Gui.Sdl.Decode.windowData2Offset");
CHECK(FIELD_SIZE(SDL_WindowEvent, data2), 4, "Gui.Sdl.Decode.windowDataSize");

/* ---- Gui.Sdl.Decode: the event types ---- */
CHECK(SDL_EVENT_QUIT, 256, "Gui.Sdl.Decode.eventQuit");
CHECK(SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED, 519, "Gui.Sdl.Decode.eventWindowPixelSizeChanged");
CHECK(SDL_EVENT_WINDOW_MINIMIZED, 521, "Gui.Sdl.Decode.eventWindowMinimized");
CHECK(SDL_EVENT_WINDOW_RESTORED, 523, "Gui.Sdl.Decode.eventWindowRestored");
CHECK(SDL_EVENT_WINDOW_FOCUS_GAINED, 526, "Gui.Sdl.Decode.eventWindowFocusGained");
CHECK(SDL_EVENT_WINDOW_FOCUS_LOST, 527, "Gui.Sdl.Decode.eventWindowFocusLost");
CHECK(SDL_EVENT_WINDOW_CLOSE_REQUESTED, 528, "Gui.Sdl.Decode.eventWindowCloseRequested");
CHECK(SDL_EVENT_KEY_DOWN, 768, "Gui.Sdl.Decode.eventKeyDown");
CHECK(SDL_EVENT_KEY_UP, 769, "Gui.Sdl.Decode.eventKeyUp");
CHECK(SDL_EVENT_TEXT_INPUT, 771, "Gui.Sdl.Decode.eventTextInput");
CHECK(SDL_EVENT_MOUSE_MOTION, 1024, "Gui.Sdl.Decode.eventMouseMotion");
CHECK(SDL_EVENT_MOUSE_BUTTON_DOWN, 1025, "Gui.Sdl.Decode.eventMouseButtonDown");
CHECK(SDL_EVENT_MOUSE_BUTTON_UP, 1026, "Gui.Sdl.Decode.eventMouseButtonUp");
CHECK(SDL_EVENT_MOUSE_WHEEL, 1027, "Gui.Sdl.Decode.eventMouseWheel");
CHECK(SDL_EVENT_GAMEPAD_AXIS_MOTION, 1616, "Gui.Sdl.Decode.eventGamepadAxisMotion");
CHECK(SDL_EVENT_GAMEPAD_BUTTON_DOWN, 1617, "Gui.Sdl.Decode.eventGamepadButtonDown");
CHECK(SDL_EVENT_GAMEPAD_BUTTON_UP, 1618, "Gui.Sdl.Decode.eventGamepadButtonUp");
CHECK(SDL_EVENT_GAMEPAD_ADDED, 1619, "Gui.Sdl.Decode.eventGamepadAdded");
CHECK(SDL_EVENT_GAMEPAD_REMOVED, 1620, "Gui.Sdl.Decode.eventGamepadRemoved");

/* ---- Gui.Sdl.Sys: init flags, window flags, audio ---- */
CHECK(SDL_INIT_AUDIO, 16, "Gui.Sdl.Sys.initAudio");
CHECK(SDL_INIT_VIDEO, 32, "Gui.Sdl.Sys.initVideo");
CHECK(SDL_INIT_JOYSTICK, 512, "Gui.Sdl.Sys.initJoystick");
CHECK(SDL_INIT_GAMEPAD, 8192, "Gui.Sdl.Sys.initGamepad");
CHECK(SDL_INIT_EVENTS, 16384, "Gui.Sdl.Sys.initEvents");
CHECK(SDL_WINDOW_FULLSCREEN, 1, "Gui.Sdl.Sys.windowFullscreen");
CHECK(SDL_WINDOW_HIDDEN, 8, "Gui.Sdl.Sys.windowHidden");
CHECK(SDL_WINDOW_MINIMIZED, 64, "Gui.Sdl.Sys.windowMinimized");
CHECK(SDL_WINDOW_RESIZABLE, 32, "Gui.Sdl.Sys.windowResizable");
CHECK(SDL_WINDOW_HIGH_PIXEL_DENSITY, 8192, "Gui.Sdl.Sys.windowHighPixelDensity");
CHECK(SDL_WINDOW_VULKAN, 268435456, "Gui.Sdl.Sys.windowVulkan");
CHECK(SDL_AUDIO_F32, 33056, "Gui.Sdl.Sys.audioF32");
CHECK(SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK, 4294967295, "Gui.Sdl.Sys.audioDeviceDefaultPlayback");
CHECK(offsetof(SDL_AudioSpec, format), 0, "Gui.Sdl.Sys.audioSpecFormatOffset");
CHECK(offsetof(SDL_AudioSpec, channels), 4, "Gui.Sdl.Sys.audioSpecChannelsOffset");
CHECK(offsetof(SDL_AudioSpec, freq), 8, "Gui.Sdl.Sys.audioSpecFreqOffset");
CHECK(sizeof(SDL_AudioSpec), 12, "Gui.Sdl.Sys.audioSpecSize");

/* ---- Gui: keycodes, scancodes, modifiers, mouse buttons, gamepad buttons and axes ---- */
CHECK(SDLK_RETURN, 13, "Gui.keyReturn");
CHECK(SDLK_ESCAPE, 27, "Gui.keyEscape");
CHECK(SDLK_BACKSPACE, 8, "Gui.keyBackspace");
CHECK(SDLK_TAB, 9, "Gui.keyTab");
CHECK(SDLK_SPACE, 32, "Gui.keySpace");
CHECK(SDLK_A, 97, "Gui.keyA");
CHECK(SDLK_D, 100, "Gui.keyD");
CHECK(SDLK_S, 115, "Gui.keyS");
CHECK(SDLK_W, 119, "Gui.keyW");
CHECK(SDLK_RIGHT, 1073741903, "Gui.keyRight");
CHECK(SDLK_LEFT, 1073741904, "Gui.keyLeft");
CHECK(SDLK_DOWN, 1073741905, "Gui.keyDown");
CHECK(SDLK_UP, 1073741906, "Gui.keyUp");
CHECK(SDL_SCANCODE_A, 4, "Gui.scanA");
CHECK(SDL_SCANCODE_D, 7, "Gui.scanD");
CHECK(SDL_SCANCODE_S, 22, "Gui.scanS");
CHECK(SDL_SCANCODE_W, 26, "Gui.scanW");
CHECK(SDL_SCANCODE_RETURN, 40, "Gui.scanReturn");
CHECK(SDL_SCANCODE_ESCAPE, 41, "Gui.scanEscape");
CHECK(SDL_SCANCODE_BACKSPACE, 42, "Gui.scanBackspace");
CHECK(SDL_SCANCODE_TAB, 43, "Gui.scanTab");
CHECK(SDL_SCANCODE_SPACE, 44, "Gui.scanSpace");
CHECK(SDL_SCANCODE_RIGHT, 79, "Gui.scanRight");
CHECK(SDL_SCANCODE_LEFT, 80, "Gui.scanLeft");
CHECK(SDL_SCANCODE_DOWN, 81, "Gui.scanDown");
CHECK(SDL_SCANCODE_UP, 82, "Gui.scanUp");
CHECK(SDL_KMOD_NONE, 0, "Gui.modNone");
CHECK(SDL_KMOD_LSHIFT, 1, "Gui.modLShift");
CHECK(SDL_KMOD_RSHIFT, 2, "Gui.modRShift");
CHECK(SDL_KMOD_SHIFT, 3, "Gui.modShift");
CHECK(SDL_KMOD_LCTRL, 64, "Gui.modLCtrl");
CHECK(SDL_KMOD_RCTRL, 128, "Gui.modRCtrl");
CHECK(SDL_KMOD_CTRL, 192, "Gui.modCtrl");
CHECK(SDL_KMOD_LALT, 256, "Gui.modLAlt");
CHECK(SDL_KMOD_RALT, 512, "Gui.modRAlt");
CHECK(SDL_KMOD_ALT, 768, "Gui.modAlt");
CHECK(SDL_BUTTON_LEFT, 1, "Gui.buttonLeft");
CHECK(SDL_BUTTON_MIDDLE, 2, "Gui.buttonMiddle");
CHECK(SDL_BUTTON_RIGHT, 3, "Gui.buttonRight");
CHECK(SDL_BUTTON_X1, 4, "Gui.buttonX1");
CHECK(SDL_BUTTON_X2, 5, "Gui.buttonX2");
CHECK(SDL_GAMEPAD_BUTTON_SOUTH, 0, "Gui.padSouth");
CHECK(SDL_GAMEPAD_BUTTON_EAST, 1, "Gui.padEast");
CHECK(SDL_GAMEPAD_BUTTON_WEST, 2, "Gui.padWest");
CHECK(SDL_GAMEPAD_BUTTON_NORTH, 3, "Gui.padNorth");
CHECK(SDL_GAMEPAD_BUTTON_BACK, 4, "Gui.padBack");
CHECK(SDL_GAMEPAD_BUTTON_GUIDE, 5, "Gui.padGuide");
CHECK(SDL_GAMEPAD_BUTTON_START, 6, "Gui.padStart");
CHECK(SDL_GAMEPAD_BUTTON_LEFT_STICK, 7, "Gui.padLeftStick");
CHECK(SDL_GAMEPAD_BUTTON_RIGHT_STICK, 8, "Gui.padRightStick");
CHECK(SDL_GAMEPAD_BUTTON_LEFT_SHOULDER, 9, "Gui.padLeftShoulder");
CHECK(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, 10, "Gui.padRightShoulder");
CHECK(SDL_GAMEPAD_BUTTON_DPAD_UP, 11, "Gui.padDpadUp");
CHECK(SDL_GAMEPAD_BUTTON_DPAD_DOWN, 12, "Gui.padDpadDown");
CHECK(SDL_GAMEPAD_BUTTON_DPAD_LEFT, 13, "Gui.padDpadLeft");
CHECK(SDL_GAMEPAD_BUTTON_DPAD_RIGHT, 14, "Gui.padDpadRight");
CHECK(SDL_GAMEPAD_AXIS_LEFTX, 0, "Gui.axisLeftX");
CHECK(SDL_GAMEPAD_AXIS_LEFTY, 1, "Gui.axisLeftY");
CHECK(SDL_GAMEPAD_AXIS_RIGHTX, 2, "Gui.axisRightX");
CHECK(SDL_GAMEPAD_AXIS_RIGHTY, 3, "Gui.axisRightY");
CHECK(SDL_GAMEPAD_AXIS_LEFT_TRIGGER, 4, "Gui.axisLeftTrigger");
CHECK(SDL_GAMEPAD_AXIS_RIGHT_TRIGGER, 5, "Gui.axisRightTrigger");
