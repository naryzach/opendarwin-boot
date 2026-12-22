# Strategy review, 22 December 2026

This covers `main` at `b301f5a` and the driver branch `feat/opendarwin-nv-iofb-extended-desktop-v0.3.6`,
last updated on 14 December. Work that exists only on the desktop, unpushed, was not seen.

## Conclusions

1. **Make the boot-drive app the product.** It is the part people can use today, and the part with the
   fewest open questions.
2. **Test NullMoth before writing more of the NVIDIA accelerator.** Another open-source project already
   offers Metal on GTX 16 to RTX 50 cards, which is the piece this plan calls "the single biggest
   unsolved piece".
3. **Treat macOS 26 as the ceiling for Intel and AMD PCs.** Park native macOS 27 on x86 as research.
4. **Merge the driver branch.** The project's best results aren't on `main`, aren't covered by CI, and
   aren't in the tracker.

## 1. The plan describes a different machine from the one being used

The README, roadmap and task M2.1 target a GTX 1660 Ti on Proxmox with macOS 12. The driver work has
happened on the desktop, on different hardware and a different macOS version.

| Machine | Graphics card | What the plan says | What has been reported |
| :-- | :-- | :-- | :-- |
| `Ryan-i9` desktop | RTX 5070 Ti (Blackwell) | Second phase, not started | Firmware boot, four monitors, GPU copies, and first 3D and compute commands on macOS 13.7.8 |
| Proxmox server | GTX 1660 Ti (Turing) | First target | macOS 12 runs in a VM and the card can be passed through. No driver results on this card |
| Lab PC | RTX 3060 (Ampere) | Not mentioned | Not a driver test machine |

The work done on Blackwell doesn't carry straight over to the other two. Turing and Ampere start their
firmware through a different route (SEC2 `booter_load`), which isn't written yet.

**Do:** make the 5070 Ti on bare metal the first driver target. Make the 1660 Ti the second, for the day
the SEC2 route is written. Give the server a job it can do now: testing boot images in a VM.

## 2. NullMoth changes the case for the NVIDIA accelerator

[NullMoth](https://github.com/nullmoth/nvidia-macos-driver) runs NVIDIA's open kernel modules on macOS
and adds a Metal driver on top of Mesa's NVK. This is what its documentation says. None of it was tested
for this review.

| | NullMoth | OpenDarwinNV |
| :-- | :-- | :-- |
| Cards | GTX 16 and RTX 20 to 50 | RTX 5070 Ti |
| Cards physically checked | RTX 5060, with RTX 5070 and 5080 reported working. Turing, Ampere and Ada are marked pending | RTX 5070 Ti |
| macOS | 15.5 or later, and 26. Its kits for older versions are experimental and had not been run on a card | 13.7.8 |
| Metal | Yes, Metal 3 | No. The accelerator kext is at v0.2.3 and has no Metal driver |
| Licence | GPL-3.0-only now. Releases up to 3.4.1 are PolyForm Noncommercial | MIT or GPL-2.0-only |
| Processor | Intel. AMD isn't listed as supported | Intel tested |

The project looked at this on 2 December. NullMoth's macOS 13 kit refused to load on 13.7.8 because it
checked for macOS 15 or 26, and the work went back to the in-house driver the same day. That was a test
of its least-supported version. Its supported versions, 15.5 and 26, don't appear in the notes.

**Do:** before writing more of `OpenDarwinNVAccel`, spend about a week on one test.

- Install macOS 15 or 26 on a **spare SSD** in the desktop. Leave the WD_BLACK SN770 Windows drive alone.
- Install NullMoth as documented. Check the desktop, all monitors, sleep, a Metal app and a full day's use.
- **If it holds up:** offer it in Studio as a separate download for people with these cards. Report the
  5070 Ti and 1660 Ti results upstream. Keep OpenDarwinNV as a research project.
- **If it doesn't:** write down why. Those reasons become the case for OpenDarwinNV, and its to-do list.

OpenDarwinNV still has things of its own: it works on macOS 13, it is small, and its licence is more
permissive. Writing it to learn is a good enough reason too. It just shouldn't be what the app waits for.

**Licences:** GPL-3.0-only code can't be copied into this repository under its current terms. Linking to
NullMoth's own download avoids that. If any code in `OpenDarwinNVAccel` was adapted from NullMoth, sort
that out before merging.

## 3. MoltenVK can't provide Metal

Several documents planned Metal as "NVK, then MoltenVK". MoltenVK goes the other way: it provides Vulkan
to apps by calling Metal, so it needs a working Metal driver underneath.

Metal on an NVIDIA card needs a Metal driver bundle written on top of Vulkan, and a translator from
Apple's compiled shaders (AIR) to SPIR-V. NullMoth is built this way.
[Indium](https://github.com/darlinghq/indium), from the Darling project, is another Metal-on-Vulkan
attempt. Both parts are large, and neither has a task in the tracker.

This is corrected in the README, `ROADMAP.md`, `MASTER_PLAN.md`, `ARCHITECTURE.md` and
`PLATFORM_ARCHITECTURE.md`. It still needs correcting in `tasks.json`, and in three files left alone here
because the driver branch edits them: `GPU_DRIVER_STATUS_AND_ROADMAP.md` §3,
`UNIVERSAL_GPU_COMPATIBILITY_PLAN.md` §3 and `MACOS_HANDOFF_RYAN_I9.md` §4.

## 4. Native macOS 27 on Intel is the weakest bet

macOS 26 is [the last release for Intel Macs](https://www.macrumors.com/2026/06/03/macos-27-wont-run-on-these-macs/),
and macOS 27 is Apple silicon only. There is no x86 kernel, and no x86 build of the system's closed
frameworks or apps.

The 99.2% figure in `AMBROSIA_TO_X86_ROADMAP.md` doesn't show otherwise. It compares the names of kernel
symbols between two **ARM** kernels. Matching names mean the interfaces were kept, not that x86 code
exists. Emulating the whole ARM system is possible and slow, which is what the VM track already does.

**Do:** park pillar L3, apart from the ARM VM research. Studio now offers macOS 27 only for VMs.

This also puts a date on the project. Apple is expected to stop security updates for macOS 26 on Intel
around 2028 (published reports differ on the year), so prefer work that pays off before then.

## 5. The scope is too wide for the time available

The plan has four pillars and 16 subplans, including new drivers for AMD, Intel Arc, Wi-Fi 7 and 10G
Ethernet. The tracker shows 10 of 37 goals done, and the driver results aren't in it.

| Keep going | Later, if needed | Park |
| :-- | :-- | :-- |
| L1: Studio, hardware check, OpenCore builder, drive writer | M4.1: boot manager and dual boot | L3: native macOS 27 on x86 |
| Merging the driver branch, then the NullMoth test | M2.1: the 1660 Ti driver | M2.3: AMD RDNA3/4 and Intel Arc drivers |
| M4.2: testing boot images in a VM on Proxmox | M1.4 `odb-setup`: the helper inside macOS | M2.4: Wi-Fi and network drivers, which other projects already cover |
| | | M4.3: Looking Glass display |

## 6. Risks in the app

| Risk | State |
| :-- | :-- |
| Writing to the wrong drive | Reduced. Each write checks the drive's identity first, and everything written is read back |
| Writing has never been tested automatically on a real drive | **Open.** Test with a USB stick you can afford to lose |
| System Integrity Protection was off on every build | Changed. It stays on unless the PC has an NVIDIA card |
| Boot files came from branches that can change at any time | Fixed. They are pinned to a commit |
| Other downloads aren't checked against a known hash | **Open.** Add SHA-256 values for OpenCore and the kexts |
| AMD processors can't start macOS from a build | **Open.** The app says so. The AMD Vanilla patches still have to be added |
| Secure Boot is off on every build | Needed for unsigned kexts. Tell users plainly |

## 7. Housekeeping

- **`PROGRESS.md` on the driver branch was edited by hand.** It is generated from `tasks.json`, which
  wasn't changed, so the next `track.py` update erases the 5070 Ti results. Put them in `tasks.json`.
- **The driver isn't built by CI.** `MASTER_PLAN.md` lists an M4 Mac mini runner, which could compile the kexts.
- **The driver branch renames fields in `gpu-catalog.json`.** The hardware check now reads both forms.
  Before, it would have ignored the file without saying so.

## Next 30 days

1. Push any desktop-only work. Merge the app changes, then the driver branch.
2. Write a boot drive to a spare USB stick and start a real PC from it. Record what fails.
3. Run the NullMoth test on a spare SSD and decide section 2.
4. Add download hashes and the AMD patches.
5. Update `tasks.json` to match section 5.

## Sources

- NullMoth: [README](https://github.com/nullmoth/nvidia-macos-driver),
  [how it works](https://github.com/nullmoth/nvidia-macos-driver/blob/main/docs/HOW-IT-WORKS.md),
  [card support](https://github.com/nullmoth/nvidia-macos-driver/blob/main/docs/CARD-SUPPORT.md),
  [changelog](https://github.com/nullmoth/nvidia-macos-driver/blob/main/CHANGELOG.md)
- MoltenVK: [Khronos overview](https://www.khronos.org/developers/linkto/vulkan-portability-and-moltenvx-layering-vulkan-over-metal)
- macOS 27 and Intel: [MacRumors](https://www.macrumors.com/2026/06/03/macos-27-wont-run-on-these-macs/),
  [Engadget](https://www.engadget.com/computing/macos-tahoe-is-the-end-of-the-line-for-intel-macs-113036626.html)
- This repository: `GPU_DRIVER_STATUS_AND_ROADMAP.md`, `GENERALIZABILITY_AND_MACOS_LESSONS.md` and commits
  `0c1e56c`, `78683d8` and `86b3a28` on the driver branch
