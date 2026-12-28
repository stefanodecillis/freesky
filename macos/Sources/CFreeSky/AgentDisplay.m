#import <Foundation/Foundation.h>
#import <objc/message.h>

#import "AgentDisplay.h"

// Without ARC: every object made here is released here, and the display is handed out with one owner.

static Class Descriptor(void) { return NSClassFromString(@"CGVirtualDisplayDescriptor"); }
static Class Settings(void) { return NSClassFromString(@"CGVirtualDisplaySettings"); }
static Class Mode(void) { return NSClassFromString(@"CGVirtualDisplayMode"); }
static Class Display(void) { return NSClassFromString(@"CGVirtualDisplay"); }

static SEL SetQueue(void) { return NSSelectorFromString(@"setDispatchQueue:"); }
static SEL InitMode(void) { return NSSelectorFromString(@"initWithWidth:height:refreshRate:"); }
static SEL InitDisplay(void) { return NSSelectorFromString(@"initWithDescriptor:"); }
static SEL Apply(void) { return NSSelectorFromString(@"applySettings:"); }

bool FSAgentDisplayIsAvailable(void) {
    return [Descriptor() instancesRespondToSelector:SetQueue()]
        && [Mode() instancesRespondToSelector:InitMode()]
        && [Display() instancesRespondToSelector:InitDisplay()]
        && [Display() instancesRespondToSelector:Apply()]
        && [Display() instancesRespondToSelector:NSSelectorFromString(@"displayID")]
        && [Settings() instancesRespondToSelector:NSSelectorFromString(@"setModes:")];
}

void *FSAgentDisplayCreate(uint32_t width, uint32_t height, const char *name, uint32_t *displayID) {
    if (!FSAgentDisplayIsAvailable() || displayID == NULL) {
        return NULL;
    }
    id descriptor = nil, mode = nil, settings = nil, display = nil;
    void *result = NULL;
    // A property that has gone raises, and that must not take FreeSky with it.
    @try {
        descriptor = [[Descriptor() alloc] init];
        // Only the message that the display has ended comes on this queue, and nobody waits for it.
        ((void (*)(id, SEL, dispatch_queue_t))objc_msgSend)(
            descriptor, SetQueue(), dispatch_get_global_queue(QOS_CLASS_UTILITY, 0));
        [descriptor setValue:[NSString stringWithUTF8String:name ?: "FreeSky"] forKey:@"name"];
        [descriptor setValue:@(width) forKey:@"maxPixelsWide"];
        [descriptor setValue:@(height) forKey:@"maxPixelsHigh"];
        // About 110 points to the inch, like an ordinary monitor.
        NSSize millimetres = NSMakeSize(width * 25.4 / 110.0, height * 25.4 / 110.0);
        [descriptor setValue:[NSValue valueWithSize:millimetres] forKey:@"sizeInMillimeters"];
        // By these macOS remembers where the display was. "FS" twice, and no real maker has that.
        [descriptor setValue:@(0x4653) forKey:@"vendorID"];
        [descriptor setValue:@(0x4653) forKey:@"productID"];
        [descriptor setValue:@(1) forKey:@"serialNum"];

        display = ((id (*)(id, SEL, id))objc_msgSend)([Display() alloc], InitDisplay(), descriptor);
        mode = ((id (*)(id, SEL, NSUInteger, NSUInteger, double))objc_msgSend)(
            [Mode() alloc], InitMode(), (NSUInteger)width, (NSUInteger)height, 60.0);
        settings = [[Settings() alloc] init];
        if (display != nil && mode != nil && settings != nil) {
            [settings setValue:@(0) forKey:@"hiDPI"];
            [settings setValue:@[mode] forKey:@"modes"];
            BOOL applied = ((BOOL (*)(id, SEL, id))objc_msgSend)(display, Apply(), settings);
            NSNumber *number = [display valueForKey:@"displayID"];
            if (applied && number.unsignedIntValue != 0) {
                *displayID = number.unsignedIntValue;
                result = (void *)[display retain];
            }
        }
    } @catch (NSException *exception) {
        result = NULL;
    }
    [display release];
    [settings release];
    [mode release];
    [descriptor release];
    return result;
}

void FSAgentDisplayRelease(void *display) {
    [(id)display release];
}
