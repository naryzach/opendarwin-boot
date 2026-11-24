KEXT_NAME := NVDATuringStartup.kext
BUNDLE_ID := org.opendarwinboot.driver.NVDATuringStartup
MACOS_DIR := $(KEXT_NAME)/Contents/MacOS

KDK ?= /Library/Developer/KDKs/KDK_12.7.6_21H1320.kdk
SYSROOT := $(KDK)/System/Library/Frameworks/Kernel.framework

CXX ?= clang++
CXXFLAGS := -std=c++17 -arch x86_64 -mkernel -fapple-kext -nostdinc \
	-fno-builtin -fno-exceptions -fno-rtti -Wall -Wextra -O2 \
	-DKERNEL -DKERNEL_PRIVATE -DDRIVER_PRIVATE -DAPPLE -DNeXT \
	-I$(SYSROOT)/Headers -I$(SYSROOT)/PrivateHeaders

LDFLAGS := -arch x86_64 -mkernel -Xlinker -kext -nostdlib -lkmodc++ -lkmod -lcc_kext

SRCS := NVDATuringStartup.cpp NVDATuringVbios.cpp
OBJS := $(SRCS:.cpp=.o)

.PHONY: all clean

all: $(MACOS_DIR)/NVDATuringStartup

$(MACOS_DIR)/NVDATuringStartup: $(OBJS) Info.plist
	@mkdir -p $(MACOS_DIR)
	$(CXX) $(LDFLAGS) $(OBJS) -o $@
	cp Info.plist $(KEXT_NAME)/Contents/Info.plist

%.o: %.cpp NVDATuringStartup.hpp
	$(CXX) $(CXXFLAGS) -c $< -o $@

clean:
	rm -rf $(OBJS) $(KEXT_NAME)
