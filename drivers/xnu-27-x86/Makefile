# Build OpenDarwinBoot x86_64 macOS 27 Compatibility Interpose Library (on macOS x86_64 / Xcode)
CC ?= clang
CFLAGS = -arch x86_64 -O2 -Wall -Wextra -dynamiclib -install_name /usr/local/lib/libodb_compat27_x86.dylib

all: libodb_compat27_x86.dylib

libodb_compat27_x86.dylib: libodb_compat27_x86.c
	$(CC) $(CFLAGS) -o $@ $<

clean:
	rm -f libodb_compat27_x86.dylib
