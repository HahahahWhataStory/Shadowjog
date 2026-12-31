#import <AppKit/AppKit.h>
#import <GameController/GameController.h>
#import <CoreHaptics/CoreHaptics.h>

void sj_prepare(void *handle) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        window.collectionBehavior |= NSWindowCollectionBehaviorFullScreenPrimary;
        // minifb initially includes the title bar in its child view's height.
        NSView *view = window.contentView;
        view.frame = view.superview.bounds;
        NSRect visible = window.screen.visibleFrame;
        NSRect frame = window.frame;
        if (visible.size.height > 0 && frame.size.height > visible.size.height) {
            frame.size.width *= visible.size.height / frame.size.height;
            frame.size.height = visible.size.height;
            frame.origin.y = visible.origin.y;
            frame.origin.x = NSMidX(visible) - frame.size.width / 2;
            [window setFrame:frame display:YES];
        }

        // minifb overrides contentRectForFrameRect. AppKit otherwise loses
        // a title bar's height when restoring the window after fullscreen.
        __block NSRect original = frame;
        NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
        [center addObserverForName:NSWindowWillEnterFullScreenNotification object:window queue:nil
                        usingBlock:^(NSNotification *note) {
            original = [note.object frame];
        }];
        [center addObserverForName:NSWindowDidExitFullScreenNotification object:window queue:nil
                        usingBlock:^(NSNotification *note) {
            NSWindow *restored = note.object;
            [restored setFrame:original display:YES];
            restored.contentView.frame = restored.contentView.superview.bounds;
        }];
    }
}

bool sj_active(void *handle) {
    return [(__bridge NSWindow *)handle isKeyWindow];
}

bool sj_is_fullscreen(void *handle) {
    return ([(__bridge NSWindow *)handle styleMask] & NSWindowStyleMaskFullScreen) != 0;
}

void sj_fullscreen(void *handle, bool on) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        if (sj_is_fullscreen(handle) != on)
            [window toggleFullScreen:nil];
    }
}

void sj_geometry(void *handle, bool pixels, double out[4]) {
    @autoreleasepool {
        NSWindow *window = (__bridge NSWindow *)handle;
        NSView *view = window.contentView;
        NSRect bounds = view.bounds;
        if (pixels) {
            bounds = [view convertRectToBacking:bounds];
        } else {
            NSPoint p = [view convertPoint:window.mouseLocationOutsideOfEventStream fromView:nil];
            out[2] = p.x - NSMinX(bounds);
            out[3] = view.isFlipped ? p.y - NSMinY(bounds) : NSMaxY(bounds) - p.y;
        }
        out[0] = bounds.size.width;
        out[1] = bounds.size.height;
    }
}

// Same layout and button order as input::State and input::BUTTONS.
typedef struct {
    uint32_t packet;
    uint16_t buttons;
    uint8_t leftTrigger, rightTrigger;
    int16_t x, y, rightX, rightY;
} PadState;

enum { Slots = 4 };
static GCController *pads[Slots];
static CHHapticEngine *engines[Slots];
static id<CHHapticPatternPlayer> players[Slots];

static void map_pad(GCExtendedGamepad *g, PadState *out) {
    GCControllerButtonInput *buttons[] = {
        g.dpad.up, g.dpad.down, g.dpad.left, g.dpad.right,
        g.buttonMenu, g.buttonOptions, g.leftThumbstickButton, g.rightThumbstickButton,
        g.leftShoulder, g.rightShoulder, nil, nil,
        g.buttonA, g.buttonB, g.buttonX, g.buttonY
    };
    for (int i = 0; i < 16; ++i)
        if (buttons[i].pressed) out->buttons |= 1u << i;
    out->leftTrigger = g.leftTrigger.value * 255;
    out->rightTrigger = g.rightTrigger.value * 255;
    out->x = g.leftThumbstick.xAxis.value * 32767;
    out->y = g.leftThumbstick.yAxis.value * 32767;
    out->rightX = g.rightThumbstick.xAxis.value * 32767;
    out->rightY = g.rightThumbstick.yAxis.value * 32767;
}

bool sj_read(uint32_t slot, PadState *out) {
    @autoreleasepool {
        NSArray<GCController *> *controllers = GCController.controllers;
        if (slot >= Slots) return false;
        GCController *pad = slot < controllers.count ? controllers[slot] : nil;
        if (pads[slot] != pad) {
            [players[slot] stopAtTime:0 error:NULL];
            players[slot] = nil;
            engines[slot] = nil;
            pads[slot] = pad;
        }
        GCExtendedGamepad *g = pad.extendedGamepad;
        if (!g) return false;
        map_pad(g, out);
        return true;
    }
}

void sj_shake(uint32_t slot, uint16_t heavy, uint16_t light) {
    @autoreleasepool {
        if (slot >= Slots) return;
        if (@available(macOS 11.0, *)) {
            [players[slot] stopAtTime:0 error:NULL];
            players[slot] = nil;
            if (!heavy && !light) return;
            if (!engines[slot])
                engines[slot] = [pads[slot].haptics createEngineWithLocality:GCHapticsLocalityDefault];
            CHHapticEngine *engine = engines[slot];
            if (![engine startAndReturnError:NULL]) return;
            // Blend the two motor strengths into intensity and sharpness.
            NSArray *parameters = @[
                [[CHHapticEventParameter alloc] initWithParameterID:CHHapticEventParameterIDHapticIntensity
                                                             value:MAX(heavy, light) / 65535.f],
                [[CHHapticEventParameter alloc] initWithParameterID:CHHapticEventParameterIDHapticSharpness
                                                             value:(float)light / (heavy + light)]
            ];
            // Cap the pulse even if the game stops polling.
            CHHapticEvent *event = [[CHHapticEvent alloc] initWithEventType:CHHapticEventTypeHapticContinuous
                                                               parameters:parameters relativeTime:0 duration:0.25];
            CHHapticPattern *pattern = [[CHHapticPattern alloc] initWithEvents:@[event] parameters:@[] error:NULL];
            players[slot] = [engine createPlayerWithPattern:pattern error:NULL];
            [players[slot] startAtTime:0 error:NULL];
        }
    }
}
