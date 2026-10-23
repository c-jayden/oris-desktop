// Generate synthetic archives only. No Messages store is opened.
#import <Foundation/Foundation.h>
int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc != 2)
            return 1;
        NSString *directory = [NSString stringWithUTF8String:argv[1]];
        NSArray *texts = @[
            @"【测试服务】验证码 482916，5分钟内有效。",
            [@"【测试服务】请核对服务状态。"
                stringByPaddingToLength:300
                             withString:@"合成内容。"
                        startingAtIndex:0]
        ];
        NSArray *names = @[ @"attributed-code.bin", @"attributed-long.bin" ];
        for (NSUInteger i = 0; i < texts.count; i++) {
            NSAttributedString *text =
                [[NSAttributedString alloc] initWithString:texts[i]];
            if (![[NSArchiver archivedDataWithRootObject:text]
                    writeToFile:[directory
                                    stringByAppendingPathComponent:names[i]]
                     atomically:YES])
                return 2;
        }
        NSMutableAttributedString *text =
            [[NSMutableAttributedString alloc] initWithString:texts[0]];
        return [[NSArchiver archivedDataWithRootObject:text]
                   writeToFile:[directory stringByAppendingPathComponent:
                                              @"mutable-code.bin"]
                    atomically:YES]
                   ? 0
                   : 3;
    }
}
