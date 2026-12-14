#import <UIKit/UIKit.h>
#import <GameController/GameController.h>

// Hardware keyboard bridge for egui/winit.
//
// winit's iOS view implements UIKeyInput, which delivers inserted text and backward deletion but
// not Tab, Escape, arrows, Return, function keys or modifier shortcuts. GCKeyboard reports raw
// HID transitions without replacing the text input responder: ordinary text and marked text keep
// flowing through PCTextInput/UIKit, while navigation, function keys and shortcuts reach Rust.

extern void pc_hardware_key(int usage, int pressed, int repeat, int modifiers);
extern void pc_hardware_modifiers(int modifiers);
extern void pc_keyboard_connection(int connected);
extern void pc_soft_keyboard_overlap(double points);
extern BOOL pc_text_input_has_marked_text(void);
extern BOOL pc_text_input_is_editing(void);

static int PCCurrentModifiers;
static NSMutableSet<NSNumber *> *PCPressedUsages;
static NSMutableSet<NSNumber *> *PCModifierUsages;

static BOOL PCIsModifierUsage(NSInteger usage) {
    return usage >= 0xE0 && usage <= 0xE7;
}

static int PCModifiersFromPressed(void) {
    int mods = 0;
    for (NSNumber *number in PCModifierUsages) {
        NSInteger usage = number.integerValue;
        if (usage == 0xE1 || usage == 0xE5) mods |= 1; // Shift
        if (usage == 0xE2 || usage == 0xE6) mods |= 2; // Alt
        if (usage == 0xE0 || usage == 0xE4) mods |= 4; // Control
        if (usage == 0xE3 || usage == 0xE7) mods |= 8; // Command/GUI
    }
    return mods;
}

static BOOL PCIsCompositionKey(NSInteger usage) {
    return usage == 0x28 || usage == 0x29 || usage == 0x2A || usage == 0x2B ||
           usage == 0x4C || (usage >= 0x4F && usage <= 0x52) ||
           (usage >= 0x04 && usage <= 0x38);
}

static void PCUpdateKeyboardConnection(void) {
    if (@available(iOS 14.0, *)) {
        GCKeyboard *keyboard = GCKeyboard.coalescedKeyboard;
        pc_keyboard_connection(keyboard != nil);
        if (keyboard == nil) {
            [PCPressedUsages removeAllObjects];
            [PCModifierUsages removeAllObjects];
            PCCurrentModifiers = 0;
            pc_hardware_modifiers(0);
            return;
        }
        keyboard.keyboardInput.keyChangedHandler = ^(GCKeyboardInput *input, GCDeviceButtonInput *button, GCKeyCode usage, BOOL pressed) {
            (void)input;
            (void)button;
            NSNumber *number = @(usage);
            if (PCIsModifierUsage(usage)) {
                if (pressed) [PCModifierUsages addObject:number];
                else [PCModifierUsages removeObject:number];
                PCCurrentModifiers = PCModifiersFromPressed();
                pc_hardware_modifiers(PCCurrentModifiers);
                return;
            }
            // UIKit owns plain Backspace while a text field is first responder and calls
            // pc_ime_backspace itself. Outside text editing the same key clears/deletes layers.
            if (usage == 0x2A && pressed && (PCCurrentModifiers & (2 | 4 | 8)) == 0 && pc_text_input_is_editing()) {
                return;
            }
            // While an IME composition is active, Return/Escape/Tab and editing/navigation keys
            // belong to marked text (confirm candidates, cancel composition, move the caret).
            // Command/Control shortcuts remain application shortcuts.
            if (pc_text_input_has_marked_text() && (PCCurrentModifiers & (4 | 8)) == 0 && PCIsCompositionKey(usage)) {
                return;
            }
            BOOL repeat = pressed && [PCPressedUsages containsObject:number];
            if (pressed) [PCPressedUsages addObject:number];
            else [PCPressedUsages removeObject:number];
            if (NSProcessInfo.processInfo.environment[@"PHOTOCRAFT_DEBUG_KEYBOARD"] != nil) {
                NSLog(@"PCKEY usage=0x%lx %@ repeat=%d mods=%d marked=%d editing=%d", (long)usage, pressed ? @"down" : @"up", repeat,
                      PCCurrentModifiers, pc_text_input_has_marked_text(), pc_text_input_is_editing());
            }
            pc_hardware_key((int)usage, pressed ? 1 : 0, repeat ? 1 : 0, PCCurrentModifiers);
        };
    }
}

static void PCKeyboardFrame(NSNotification *note, BOOL showing) {
    NSValue *frameValue = note.userInfo[UIKeyboardFrameEndUserInfoKey];
    if (frameValue == nil) return;
    CGRect screenFrame = frameValue.CGRectValue;
    CGRect intersection = CGRectIntersection(UIScreen.mainScreen.bounds, screenFrame);
    CGFloat overlap = 0;
    if (showing && !CGRectIsNull(intersection)) {
        // Floating and split keyboards do not cover the whole bottom edge. Only a keyboard
        // anchored across most of the width reduces the app's root rect.
        CGFloat width = CGRectGetWidth(UIScreen.mainScreen.bounds);
        if (CGRectGetWidth(intersection) >= width * 0.75 && CGRectGetMinY(screenFrame) < CGRectGetMaxY(UIScreen.mainScreen.bounds)) {
            overlap = CGRectGetHeight(intersection);
        }
    }
    pc_soft_keyboard_overlap((double)overlap);
}

__attribute__((visibility("default"))) void pc_install_hardware_keyboard(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        PCPressedUsages = [NSMutableSet set];
        PCModifierUsages = [NSMutableSet set];
        NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
        [center addObserverForName:GCKeyboardDidConnectNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
            (void)note;
            PCUpdateKeyboardConnection();
        }];
        [center addObserverForName:GCKeyboardDidDisconnectNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
            (void)note;
            PCUpdateKeyboardConnection();
        }];
        [center addObserverForName:UIKeyboardWillChangeFrameNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
            PCKeyboardFrame(note, YES);
        }];
        [center addObserverForName:UIKeyboardWillHideNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
            PCKeyboardFrame(note, NO);
        }];
        PCUpdateKeyboardConnection();
        NSLog(@"PCHardwareKeyboard: installed=1");
    });
}
