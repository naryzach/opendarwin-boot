# Build OpenDarwinNV.kext on macOS (Catalina 10.15 through Tahoe 26)
# Usage: make KDK=/Library/Developer/KDKs/KDK_12.7.6_21H1320.kdk
KDK ?= $(shell ls -d /Library/Developer/KDKs/KDK_*.kdk 2>/dev/null | tail -n 1)
KEXT := OpenDarwinNV.kext
BIN  := $(KEXT)/Contents/MacOS/OpenDarwinNV

CXX := clang++
CXXFLAGS := -arch x86_64 -mkernel -fno-builtin -fno-exceptions -fno-rtti \
	-fno-common -fapple-kext -O2 -Wall -Wextra \
	-I$(KDK)/System/Library/Frameworks/Kernel.framework/Headers \
	-I$(KDK)/System/Library/Frameworks/Kernel.framework/PrivateHeaders \
	-D__KERNEL__ -DKERNEL -DKERNEL_PRIVATE -DDRIVER_PRIVATE -DAPPLE -DNeXT

LDFLAGS := -arch x86_64 -Xlinker -kext -nostdlib -lkmodc++ -lkmod -lcc_kext

all: $(BIN)

$(BIN): OpenDarwinNV.cpp OpenDarwinNV.hpp Info.plist
	@if [ -z "$(KDK)" ] || [ ! -d "$(KDK)" ]; then \
		echo "ERROR: No macOS KDK found. Install a matching Apple KDK or pass KDK=/path/to/KDK.kdk"; \
		exit 1; \
	fi
	mkdir -p $(KEXT)/Contents/MacOS
	cp Info.plist $(KEXT)/Contents/Info.plist
	$(CXX) $(CXXFLAGS) -c OpenDarwinNV.cpp -o OpenDarwinNV.o
	$(CXX) $(LDFLAGS) OpenDarwinNV.o -o $(BIN)
	codesign --force --sign - $(KEXT)
	@echo "Built $(KEXT) cleanly against $(KDK)"

load: all
	sudo chown -R root:wheel $(KEXT)
	sudo chmod -R 755 $(KEXT)
	if command -v kmutil >/dev/null 2>&1; then \
		sudo kmutil load -p $(KEXT); \
	else \
		sudo kextload -v $(KEXT); \
	fi

clean:
	rm -rf $(KEXT) OpenDarwinNV.o
