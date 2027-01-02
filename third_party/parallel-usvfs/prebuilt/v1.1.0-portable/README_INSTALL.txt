Parallel USVFS v1.1.0, Portable Release
=======================================

Included files
--------------
- usvfs_x64.dll       64-bit portable Parallel USVFS with no MO2 binary patches or game code
- usvfs_x86.dll       32-bit portable Parallel USVFS matching the FastMeta_v1 shared-memory layout
- usvfs_proxy_x64.exe 64-bit proxy helper
- usvfs_proxy_x86.exe 32-bit proxy helper
- LICENSE             GNU GPL v3.0 or later with the GPLv3 Section 7 linking exception
- licenses/           Third-party dependency licenses

Install both usvfs_x64.dll and usvfs_x86.dll together. Parallel USVFS changes the internal
shared-memory layout to FastMeta_v1, so mixing Parallel USVFS usvfs_x64.dll with a stock
usvfs_x86.dll breaks 32-bit tools and games.

Installation
------------
1. Close Mod Organizer 2 and any running games or modding tools.
2. Open your Mod Organizer 2 folder where ModOrganizer.exe lives.
3. Back up these four stock files:
   usvfs_x64.dll, usvfs_x86.dll, usvfs_proxy_x64.exe, and usvfs_proxy_x86.exe.
4. Extract those four files from this archive into your Mod Organizer 2 folder.

Rollback
--------
Close Mod Organizer 2, delete the four Parallel USVFS files, and restore your backups.

Troubleshooting kill switches
-----------------------------
Set any of these environment variables to 1 before starting MO2:
- USVFS_NO_PARALLEL_LINK=1  Disables parallel bulk linking
- USVFS_NO_FAST_RUNTIME=1   Disables all runtime hook caches
- USVFS_NO_STAT_CACHE=1     Disables cached file stat shortcuts only

Source and license
------------------
Source code: https://github.com/theosw/ParallelUSVFS at tag v1.1.0
Upstream:    https://github.com/ModOrganizer2/usvfs based on PR #99, commit bd4bfc6
Licensed under the GNU General Public License v3.0 or later with the GPLv3 Section 7
linking exception. See LICENSE and licenses/ for full terms.
