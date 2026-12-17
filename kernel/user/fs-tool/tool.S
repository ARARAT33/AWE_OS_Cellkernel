# fs-tool: ELF64 user program proving the writable ramfs overlay
# and the Stat/ReadDir syscalls from CPL3.
#
# Run from the serial shell (`run /bin/fs-tool`) or spawned by path.
# It proves Create refuses a read-only base path (ERR_PERMISSION),
# a traversal path (ERR_INVALID_ARGUMENT), and a kernel path
# pointer (ERR_PERMISSION); creates /tmp/note.txt, writes it via
# the Write syscall on the file fd (kernel-buffer and bogus-fd
# writes refused), reopens and reads it back byte for byte (a
# Write on the read-only descriptor refused), Stats the writable
# file, /etc/motd, and the /bin directory (unknown/traversal paths
# and kernel/read-only output buffers refused), ReadDirs /tmp and
# / (past-the-end, file-as-directory, and kernel-pointer refusals),
# then creates /tmp/scratch.txt, truncates it, verifies the
# truncated contents, unlinks it, and proves Stat/Unlink after
# unlink and Unlink of a base file are refused; Mkdirs /tmp/work
# with a file inside, Rmdirs it once emptied and re-Mkdirs it;
# then Renames: refusal table (base either side, traversal,
# missing source, existing destination, missing destination
# parent, /tmp itself, directory into itself, kernel pointer,
# reserved argument), a cross-directory file rename and back
# (Stat proves old name gone, new name keeps size), and a
# directory rename with a child inside and back (the child's
# path is rewritten with the subtree). /tmp/note.txt and the
# empty /tmp/work are left in place so the shell can
# `ls`/`cat`/`stat`/`rmdir`/`mv` afterwards.
# Public CELL ABI only: Exit=1, Read=7, Write=8, Open=10, Close=11,
# Stat=13, ReadDir=14, Create=15, Unlink=16, Truncate=17, Seek=18,
# Mkdir=19, Rmdir=20, Rename=21;
# number in
# RAX, args in RDI/RSI/RDX. Every self-check failure exits with a
# distinct non-zero status.

    .intel_syntax noprefix

    .section .text, "ax"
    .global _start
_start:
    mov ax, cs
    and eax, 3
    cmp eax, 3
    jne .Lfail_cpl

    mov rbp, rsp                # rbp = &argc for the whole program
    cmp qword ptr [rbp], 1      # argc >= 1 (extra args ignored)
    jb .Lfail_argc
    mov rsi, qword ptr [rbp + 8]        # argv[0]
    lea rdi, [rip + expect_argv0]
    mov edx, 7
    call streq
    test rax, rax
    jz .Lfail_argv0

    lea rsi, [rip + msg_start]
    lea rdx, [rip + msg_start_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_start

    # Create("/etc/motd"): read-only base -> ERR_PERMISSION=2.
    lea rdi, [rip + path_motd]
    call do_create
    cmp rax, 2
    jne .Lfail_create_readonly
    # Create("/tmp/../etc/motd"): traversal -> ERR_INVALID_ARGUMENT=1.
    lea rdi, [rip + path_traversal]
    call do_create
    cmp rax, 1
    jne .Lfail_create_traversal
    # Create(kernel_ptr): outside the user window -> ERR_PERMISSION=2.
    mov edi, 0x100000
    call do_create
    cmp rax, 2
    jne .Lfail_create_kernel

    # Create /tmp/note.txt (fd 3) and write it through the file fd.
    lea rdi, [rip + path_note]
    call do_create
    cmp rax, 3
    jne .Lfail_create_note
    mov edi, 3
    lea rsi, [rip + note_text]
    lea rdx, [rip + note_text_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write_fd
    cmp rax, rbx
    jne .Lfail_write_note
    cmp rbx, 26
    jne .Lfail_write_note_len
    # Write(3, kernel_ptr, 8): refused, never dereferenced.
    mov edi, 3
    mov esi, 0x100000
    mov edx, 8
    call do_write_fd
    cmp rax, 2
    jne .Lfail_write_kernel_buf
    # Write(99, buf, 8): bogus fd -> ERR_INVALID_ARGUMENT=1.
    mov edi, 99
    lea rsi, [rip + note_text]
    mov edx, 8
    call do_write_fd
    cmp rax, 1
    jne .Lfail_write_bad_fd
    # Truncate past the per-file cap -> ERR_NO_MEMORY=5, unchanged.
    mov edi, 3
    mov esi, 8193
    call do_truncate
    cmp rax, 5
    jne .Lfail_truncate_oversize
    mov edi, 3
    call do_close
    test rax, rax
    jnz .Lfail_close_note

    # Reopen read-only, prove Write/Truncate on it are refused,
    # read the exact bytes back, and print them.
    lea rdi, [rip + path_note]
    call do_open
    cmp rax, 3
    jne .Lfail_open_note
    mov edi, 3
    lea rsi, [rip + note_text]
    mov edx, 8
    call do_write_fd
    cmp rax, 2
    jne .Lfail_write_ro_fd
    mov edi, 3
    mov esi, 1
    call do_truncate
    cmp rax, 2
    jne .Lfail_truncate_ro_fd
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 64
    call do_read
    cmp rax, 26
    jne .Lfail_read_note_len
    lea rsi, [rip + read_buf]
    lea rdi, [rip + note_text]
    mov edx, 26
    call memeq
    test rax, rax
    jz .Lfail_read_note_bytes
    lea rsi, [rip + read_buf]
    mov edx, 26
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_contents
    # Seek SET 20 -> 20; the tail read is note_text[20..26].
    mov edi, 3
    mov esi, 20
    xor edx, edx                # SEEK_SET
    call do_seek
    cmp rax, 20
    jne .Lfail_seek_set
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 64
    call do_read
    cmp rax, 6
    jne .Lfail_seek_read_len
    lea rsi, [rip + read_buf]
    lea rdi, [rip + note_text + 20]
    mov edx, 6
    call memeq
    test rax, rax
    jz .Lfail_seek_read_bytes
    # Seek END -26 -> 0, then CUR +26 -> 26 (back at EOF).
    mov edi, 3
    mov rsi, -26
    mov edx, 2                  # SEEK_END
    call do_seek
    test rax, rax
    jnz .Lfail_seek_end
    mov edi, 3
    mov esi, 26
    mov edx, 1                  # SEEK_CUR
    call do_seek
    cmp rax, 26
    jne .Lfail_seek_cur
    # Seek refusals leave the offset unmoved: before 0, unknown
    # whence, bogus fd -> ERR_INVALID_ARGUMENT=1.
    mov edi, 3
    mov rsi, -27
    mov edx, 1
    call do_seek
    cmp rax, 1
    jne .Lfail_seek_negative
    mov edi, 3
    xor esi, esi
    mov edx, 3
    call do_seek
    cmp rax, 1
    jne .Lfail_seek_whence
    mov edi, 99
    xor esi, esi
    xor edx, edx
    call do_seek
    cmp rax, 1
    jne .Lfail_seek_bad_fd
    # Seek past EOF is allowed; Read there is EOF (0).
    mov edi, 3
    mov esi, 100
    xor edx, edx
    call do_seek
    cmp rax, 100
    jne .Lfail_seek_past_eof
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 64
    call do_read
    test rax, rax
    jnz .Lfail_seek_eof_read
    mov edi, 3
    call do_close
    test rax, rax
    jnz .Lfail_close_note2

    # Stat /tmp/note.txt: size=26 kind=file(0) writable=1 children=0.
    lea rdi, [rip + path_note]
    lea rsi, [rip + stat_buf]
    call do_stat
    test rax, rax
    jnz .Lfail_stat_note
    cmp qword ptr [rip + stat_buf], 26
    jne .Lfail_stat_note_size
    cmp qword ptr [rip + stat_buf + 8], 0
    jne .Lfail_stat_note_kind
    cmp qword ptr [rip + stat_buf + 16], 1
    jne .Lfail_stat_note_writable
    # Stat /etc/motd: size=44 kind=file writable=0.
    lea rdi, [rip + path_motd]
    lea rsi, [rip + stat_buf]
    call do_stat
    test rax, rax
    jnz .Lfail_stat_motd
    cmp qword ptr [rip + stat_buf], 44
    jne .Lfail_stat_motd_size
    cmp qword ptr [rip + stat_buf + 16], 0
    jne .Lfail_stat_motd_writable
    # Stat /bin: kind=directory(1) children=5.
    lea rdi, [rip + path_bin]
    lea rsi, [rip + stat_buf]
    call do_stat
    test rax, rax
    jnz .Lfail_stat_bin
    cmp qword ptr [rip + stat_buf + 8], 1
    jne .Lfail_stat_bin_kind
    cmp qword ptr [rip + stat_buf + 24], 5
    jne .Lfail_stat_bin_children
    # Stat refusals: unknown, traversal, kernel out, read-only out.
    lea rdi, [rip + path_unknown]
    lea rsi, [rip + stat_buf]
    call do_stat
    cmp rax, 3
    jne .Lfail_stat_unknown
    lea rdi, [rip + path_traversal2]
    lea rsi, [rip + stat_buf]
    call do_stat
    cmp rax, 1
    jne .Lfail_stat_traversal
    lea rdi, [rip + path_note]
    mov esi, 0x100000
    call do_stat
    cmp rax, 2
    jne .Lfail_stat_kernel_out
    lea rdi, [rip + path_note]
    lea rsi, [rip + ro_out]
    call do_stat
    cmp rax, 2
    jne .Lfail_stat_ro_out

    # ReadDir /tmp entry 0: name=note.txt size=26 kind=file writable=1.
    lea rdi, [rip + path_tmp]
    xor esi, esi
    lea rdx, [rip + dir_buf]
    call do_readdir
    test rax, rax
    jnz .Lfail_readdir_tmp
    lea rsi, [rip + dir_buf]
    lea rdi, [rip + expect_note_name]
    mov edx, 8
    call memeq
    test rax, rax
    jz .Lfail_readdir_tmp_name
    cmp byte ptr [rip + dir_buf + 8], 0
    jne .Lfail_readdir_tmp_nul
    cmp qword ptr [rip + dir_buf + 64], 26
    jne .Lfail_readdir_tmp_size
    cmp qword ptr [rip + dir_buf + 72], 0
    jne .Lfail_readdir_tmp_kind
    cmp qword ptr [rip + dir_buf + 80], 1
    jne .Lfail_readdir_tmp_writable
    cmp qword ptr [rip + dir_buf + 88], 8
    jne .Lfail_readdir_tmp_namelen
    # ReadDir /tmp entry 1: past the end -> ERR_NOT_FOUND=3.
    lea rdi, [rip + path_tmp]
    mov esi, 1
    lea rdx, [rip + dir_buf]
    call do_readdir
    cmp rax, 3
    jne .Lfail_readdir_tmp_eof
    # ReadDir / entry 0: name=bin kind=directory.
    lea rdi, [rip + path_root]
    xor esi, esi
    lea rdx, [rip + dir_buf]
    call do_readdir
    test rax, rax
    jnz .Lfail_readdir_root
    lea rsi, [rip + dir_buf]
    lea rdi, [rip + expect_bin_name]
    mov edx, 3
    call memeq
    test rax, rax
    jz .Lfail_readdir_root_name
    cmp qword ptr [rip + dir_buf + 72], 1
    jne .Lfail_readdir_root_kind
    # ReadDir refusals: file as directory, kernel dir pointer.
    lea rdi, [rip + path_motd]
    xor esi, esi
    lea rdx, [rip + dir_buf]
    call do_readdir
    cmp rax, 1
    jne .Lfail_readdir_file
    mov edi, 0x100000
    xor esi, esi
    lea rdx, [rip + dir_buf]
    call do_readdir
    cmp rax, 2
    jne .Lfail_readdir_kernel

    # Create /tmp/scratch.txt, write 6 bytes, truncate to 3.
    lea rdi, [rip + path_scratch]
    call do_create
    cmp rax, 3
    jne .Lfail_create_scratch
    mov edi, 3
    lea rsi, [rip + scratch_text]
    mov edx, 6
    call do_write_fd
    cmp rax, 6
    jne .Lfail_write_scratch
    mov edi, 3
    mov esi, 3
    call do_truncate
    test rax, rax
    jnz .Lfail_truncate_scratch
    mov edi, 3
    call do_close
    test rax, rax
    jnz .Lfail_close_scratch
    lea rdi, [rip + path_scratch]
    call do_open
    cmp rax, 3
    jne .Lfail_open_scratch
    mov edi, 3
    lea rsi, [rip + read_buf]
    mov edx, 64
    call do_read
    cmp rax, 3
    jne .Lfail_read_scratch_len
    lea rsi, [rip + read_buf]
    lea rdi, [rip + scratch_text]
    mov edx, 3
    call memeq
    test rax, rax
    jz .Lfail_read_scratch_bytes
    mov edi, 3
    call do_close
    test rax, rax
    jnz .Lfail_close_scratch2

    # Unlink scratch; afterwards Stat/Unlink refuse, and a base
    # file can never be unlinked.
    lea rdi, [rip + path_scratch]
    call do_unlink
    test rax, rax
    jnz .Lfail_unlink_scratch
    lea rdi, [rip + path_scratch]
    lea rsi, [rip + stat_buf]
    call do_stat
    cmp rax, 3
    jne .Lfail_stat_after_unlink
    lea rdi, [rip + path_scratch]
    call do_unlink
    cmp rax, 3
    jne .Lfail_unlink_again
    lea rdi, [rip + path_motd]
    call do_unlink
    cmp rax, 2
    jne .Lfail_unlink_base


    # Mkdir /tmp/work: real directory object; refusals: again
    # (ERR_BUSY=4), base area (2), unknown parent (3), file parent
    # (1). Then a file inside it, Stat/ReadDir see both, and
    # Create over the directory is ERR_BUSY.
    lea rdi, [rip + path_work]
    call do_mkdir
    test rax, rax
    jnz .Lfail_mkdir_work
    lea rdi, [rip + path_work]
    call do_mkdir
    cmp rax, 4
    jne .Lfail_mkdir_again
    lea rdi, [rip + path_etc_x]
    call do_mkdir
    cmp rax, 2
    jne .Lfail_mkdir_base
    lea rdi, [rip + path_nope_x]
    call do_mkdir
    cmp rax, 3
    jne .Lfail_mkdir_no_parent
    lea rdi, [rip + path_note_sub]
    call do_mkdir
    cmp rax, 1
    jne .Lfail_mkdir_file_parent
    lea rdi, [rip + path_work]
    call do_create
    cmp rax, 4
    jne .Lfail_create_over_dir
    lea rdi, [rip + path_inner]
    call do_create
    cmp rax, 3
    jne .Lfail_create_inner
    mov edi, 3
    lea rsi, [rip + scratch_text]
    mov edx, 6
    call do_write_fd
    cmp rax, 6
    jne .Lfail_write_inner
    mov edi, 3
    call do_close
    test rax, rax
    jnz .Lfail_close_inner
    lea rdi, [rip + path_work]
    lea rsi, [rip + stat_buf]
    call do_stat
    test rax, rax
    jnz .Lfail_stat_work
    cmp qword ptr [rip + stat_buf + 8], 1
    jne .Lfail_stat_work_kind
    cmp qword ptr [rip + stat_buf + 16], 1
    jne .Lfail_stat_work_writable
    cmp qword ptr [rip + stat_buf + 24], 1
    jne .Lfail_stat_work_children
    lea rdi, [rip + path_work]
    xor esi, esi
    lea rdx, [rip + dir_buf]
    call do_readdir
    test rax, rax
    jnz .Lfail_readdir_work
    lea rsi, [rip + dir_buf]
    lea rdi, [rip + expect_inner_name]
    mov edx, 9
    call memeq
    test rax, rax
    jz .Lfail_readdir_work_name
    cmp qword ptr [rip + dir_buf + 64], 6
    jne .Lfail_readdir_work_size

    # Rmdir refusals: non-empty /tmp/work (ERR_BUSY=4), a regular
    # file (1), protected /tmp and base /bin (2), missing (3).
    # Then unlink the inner file, Rmdir succeeds, again is 3,
    # Stat no longer sees it, and Mkdir reuses the freed slot --
    # leaving the empty /tmp/work for the shell `rmdir` proof.
    lea rdi, [rip + path_work]
    call do_rmdir
    cmp rax, 4
    jne .Lfail_rmdir_nonempty
    lea rdi, [rip + path_note]
    call do_rmdir
    cmp rax, 1
    jne .Lfail_rmdir_file
    lea rdi, [rip + path_tmp]
    call do_rmdir
    cmp rax, 2
    jne .Lfail_rmdir_tmp
    lea rdi, [rip + path_bin]
    call do_rmdir
    cmp rax, 2
    jne .Lfail_rmdir_bin
    lea rdi, [rip + path_nope]
    call do_rmdir
    cmp rax, 3
    jne .Lfail_rmdir_missing
    lea rdi, [rip + path_inner]
    call do_unlink
    test rax, rax
    jnz .Lfail_unlink_inner
    lea rdi, [rip + path_work]
    call do_rmdir
    test rax, rax
    jnz .Lfail_rmdir_work
    lea rdi, [rip + path_work]
    call do_rmdir
    cmp rax, 3
    jne .Lfail_rmdir_again
    lea rdi, [rip + path_work]
    lea rsi, [rip + stat_buf]
    call do_stat
    cmp rax, 3
    jne .Lfail_stat_after_rmdir
    lea rdi, [rip + path_work]
    call do_mkdir
    test rax, rax
    jnz .Lfail_mkdir_after_rmdir

    # Rename refusals: base source (2), base destination (2),
    # traversal source (1), missing source (3), existing
    # destination directory (4), src == dst (4), missing
    # destination parent (3), /tmp itself (2), directory into
    # its own subtree (1), kernel source pointer (2), non-zero
    # reserved argument (1). Nothing moves on any refusal.
    lea rdi, [rip + path_motd]
    lea rsi, [rip + path_nope]
    call do_rename
    cmp rax, 2
    jne .Lfail_rename_base_src
    lea rdi, [rip + path_note]
    lea rsi, [rip + path_etc_x]
    call do_rename
    cmp rax, 2
    jne .Lfail_rename_base_dst
    lea rdi, [rip + path_traversal]
    lea rsi, [rip + path_nope]
    call do_rename
    cmp rax, 1
    jne .Lfail_rename_traversal
    lea rdi, [rip + path_nope]
    lea rsi, [rip + path_tmp_x]
    call do_rename
    cmp rax, 3
    jne .Lfail_rename_missing
    lea rdi, [rip + path_note]
    lea rsi, [rip + path_work]
    call do_rename
    cmp rax, 4
    jne .Lfail_rename_dst_exists
    lea rdi, [rip + path_note]
    lea rsi, [rip + path_note]
    call do_rename
    cmp rax, 4
    jne .Lfail_rename_same
    lea rdi, [rip + path_note]
    lea rsi, [rip + path_nope_x]
    call do_rename
    cmp rax, 3
    jne .Lfail_rename_no_parent
    lea rdi, [rip + path_tmp]
    lea rsi, [rip + path_tmp_x]
    call do_rename
    cmp rax, 2
    jne .Lfail_rename_tmp
    lea rdi, [rip + path_work]
    lea rsi, [rip + path_work_sub]
    call do_rename
    cmp rax, 1
    jne .Lfail_rename_into_itself
    mov edi, 0x100000
    lea rsi, [rip + path_tmp_x]
    call do_rename
    cmp rax, 2
    jne .Lfail_rename_kernel_src
    lea rdi, [rip + path_note]
    lea rsi, [rip + path_tmp_x]
    mov edx, 1
    mov eax, 21
    syscall
    cmp rax, 1
    jne .Lfail_rename_reserved

    # Cross-directory file rename and back: old name is gone,
    # new name keeps the exact size, then it moves back so the
    # shell still finds /tmp/note.txt.
    lea rdi, [rip + path_note]
    lea rsi, [rip + path_work_note]
    call do_rename
    test rax, rax
    jnz .Lfail_rename_note_into_work
    lea rdi, [rip + path_note]
    lea rsi, [rip + stat_buf]
    call do_stat
    cmp rax, 3
    jne .Lfail_stat_old_note_gone
    lea rdi, [rip + path_work_note]
    lea rsi, [rip + stat_buf]
    call do_stat
    test rax, rax
    jnz .Lfail_stat_moved_note
    cmp qword ptr [rip + stat_buf], 26
    jne .Lfail_stat_moved_note_size
    lea rdi, [rip + path_work_note]
    lea rsi, [rip + path_note]
    call do_rename
    test rax, rax
    jnz .Lfail_rename_note_back

    # Directory rename moves the whole subtree: a child file's
    # path is rewritten under the new directory name, the old
    # directory is gone, and renaming back + unlinking the child
    # leaves the empty /tmp/work for the shell proofs.
    lea rdi, [rip + path_inner]
    call do_create
    cmp rax, 3
    jne .Lfail_create_inner2
    mov edi, 3
    lea rsi, [rip + scratch_text]
    mov edx, 6
    call do_write_fd
    cmp rax, 6
    jne .Lfail_write_inner2
    mov edi, 3
    call do_close
    test rax, rax
    jnz .Lfail_close_inner2
    lea rdi, [rip + path_work]
    lea rsi, [rip + path_moved]
    call do_rename
    test rax, rax
    jnz .Lfail_rename_work_moved
    lea rdi, [rip + path_moved_inner]
    lea rsi, [rip + stat_buf]
    call do_stat
    test rax, rax
    jnz .Lfail_stat_moved_inner
    cmp qword ptr [rip + stat_buf], 6
    jne .Lfail_stat_moved_inner_size
    lea rdi, [rip + path_work]
    lea rsi, [rip + stat_buf]
    call do_stat
    cmp rax, 3
    jne .Lfail_stat_work_gone
    lea rdi, [rip + path_moved]
    lea rsi, [rip + path_work]
    call do_rename
    test rax, rax
    jnz .Lfail_rename_moved_back
    lea rdi, [rip + path_inner]
    call do_unlink
    test rax, rax
    jnz .Lfail_unlink_inner2

    lea rsi, [rip + msg_done]
    lea rdx, [rip + msg_done_end]
    sub rdx, rsi
    mov rbx, rdx
    call do_write
    cmp rax, rbx
    jne .Lfail_write_done

    xor edi, edi                # Exit(0)
    jmp do_exit

# streq(rsi=str, rdi=expected, rdx=len) -> rax: 1 iff str == expected
# and str[len] is the NUL terminator.
streq:
    xor ecx, ecx
.Lstreq_loop:
    cmp rcx, rdx
    je .Lstreq_end
    mov al, byte ptr [rsi + rcx]
    cmp al, byte ptr [rdi + rcx]
    jne .Lstreq_no
    inc rcx
    jmp .Lstreq_loop
.Lstreq_end:
    cmp byte ptr [rsi + rdx], 0
    jne .Lstreq_no
    mov eax, 1
    ret
.Lstreq_no:
    xor eax, eax
    ret

# memeq(rsi=a, rdi=b, rdx=len) -> rax: 1 iff the len bytes match.
memeq:
    xor ecx, ecx
.Lmemeq_loop:
    cmp rcx, rdx
    je .Lmemeq_yes
    mov al, byte ptr [rsi + rcx]
    cmp al, byte ptr [rdi + rcx]
    jne .Lmemeq_no
    inc rcx
    jmp .Lmemeq_loop
.Lmemeq_yes:
    mov eax, 1
    ret
.Lmemeq_no:
    xor eax, eax
    ret

# do_write(rsi=buf, rdx=len) -> rax: public Write(1, buf, len).
do_write:
    mov edi, 1
    mov eax, 8
    syscall
    ret

# do_write_fd(rdi=fd, rsi=buf, rdx=len) -> rax: public Write.
do_write_fd:
    mov eax, 8
    syscall
    ret

# do_open(rdi=path) -> rax: public Open(path, 0, 0).
do_open:
    xor esi, esi
    xor edx, edx
    mov eax, 10
    syscall
    ret

# do_read(rdi=fd, rsi=buf, rdx=len) -> rax: public Read.
do_read:
    mov eax, 7
    syscall
    ret

# do_close(rdi=fd) -> rax: public Close(fd, 0, 0).
do_close:
    xor esi, esi
    xor edx, edx
    mov eax, 11
    syscall
    ret

# do_stat(rdi=path, rsi=out) -> rax: public Stat(path, out, 0).
do_stat:
    xor edx, edx
    mov eax, 13
    syscall
    ret

# do_readdir(rdi=dir, rsi=index, rdx=out) -> rax: public ReadDir.
do_readdir:
    mov eax, 14
    syscall
    ret

# do_create(rdi=path) -> rax: public Create(path, 0, 0).
do_create:
    xor esi, esi
    xor edx, edx
    mov eax, 15
    syscall
    ret

# do_unlink(rdi=path) -> rax: public Unlink(path, 0, 0).
do_unlink:
    xor esi, esi
    xor edx, edx
    mov eax, 16
    syscall
    ret

# do_truncate(rdi=fd, rsi=len) -> rax: public Truncate(fd, len, 0).
do_truncate:
    xor edx, edx
    mov eax, 17
    syscall
    ret

# do_seek(rdi=fd, rsi=delta, rdx=whence) -> rax: public Seek.
do_seek:
    mov eax, 18
    syscall
    ret

# do_mkdir(rdi=path) -> rax: public Mkdir(path, 0, 0).
do_mkdir:
    xor esi, esi
    xor edx, edx
    mov eax, 19
    syscall
    ret

# do_rmdir(rdi=path) -> rax: public Rmdir(path, 0, 0).
do_rmdir:
    xor esi, esi
    xor edx, edx
    mov eax, 20
    syscall
    ret

# do_rename(rdi=src, rsi=dst) -> rax: public Rename(src, dst, 0).
do_rename:
    xor edx, edx
    mov eax, 21
    syscall
    ret

.Lfail_cpl:
    mov edi, 3
    jmp do_exit
.Lfail_argc:
    mov edi, 4
    jmp do_exit
.Lfail_argv0:
    mov edi, 5
    jmp do_exit
.Lfail_write_start:
    mov edi, 6
    jmp do_exit
.Lfail_create_readonly:
    mov edi, 7
    jmp do_exit
.Lfail_create_traversal:
    mov edi, 8
    jmp do_exit
.Lfail_create_kernel:
    mov edi, 9
    jmp do_exit
.Lfail_create_note:
    mov edi, 10
    jmp do_exit
.Lfail_write_note:
    mov edi, 11
    jmp do_exit
.Lfail_write_note_len:
    mov edi, 12
    jmp do_exit
.Lfail_write_kernel_buf:
    mov edi, 13
    jmp do_exit
.Lfail_write_bad_fd:
    mov edi, 14
    jmp do_exit
.Lfail_truncate_oversize:
    mov edi, 15
    jmp do_exit
.Lfail_close_note:
    mov edi, 16
    jmp do_exit
.Lfail_open_note:
    mov edi, 17
    jmp do_exit
.Lfail_write_ro_fd:
    mov edi, 18
    jmp do_exit
.Lfail_truncate_ro_fd:
    mov edi, 19
    jmp do_exit
.Lfail_read_note_len:
    mov edi, 20
    jmp do_exit
.Lfail_read_note_bytes:
    mov edi, 21
    jmp do_exit
.Lfail_write_contents:
    mov edi, 22
    jmp do_exit
.Lfail_close_note2:
    mov edi, 23
    jmp do_exit
.Lfail_stat_note:
    mov edi, 24
    jmp do_exit
.Lfail_stat_note_size:
    mov edi, 25
    jmp do_exit
.Lfail_stat_note_kind:
    mov edi, 26
    jmp do_exit
.Lfail_stat_note_writable:
    mov edi, 27
    jmp do_exit
.Lfail_stat_motd:
    mov edi, 28
    jmp do_exit
.Lfail_stat_motd_size:
    mov edi, 29
    jmp do_exit
.Lfail_stat_motd_writable:
    mov edi, 30
    jmp do_exit
.Lfail_stat_bin:
    mov edi, 31
    jmp do_exit
.Lfail_stat_bin_kind:
    mov edi, 32
    jmp do_exit
.Lfail_stat_bin_children:
    mov edi, 33
    jmp do_exit
.Lfail_stat_unknown:
    mov edi, 34
    jmp do_exit
.Lfail_stat_traversal:
    mov edi, 35
    jmp do_exit
.Lfail_stat_kernel_out:
    mov edi, 36
    jmp do_exit
.Lfail_stat_ro_out:
    mov edi, 37
    jmp do_exit
.Lfail_readdir_tmp:
    mov edi, 38
    jmp do_exit
.Lfail_readdir_tmp_name:
    mov edi, 39
    jmp do_exit
.Lfail_readdir_tmp_nul:
    mov edi, 40
    jmp do_exit
.Lfail_readdir_tmp_size:
    mov edi, 41
    jmp do_exit
.Lfail_readdir_tmp_kind:
    mov edi, 42
    jmp do_exit
.Lfail_readdir_tmp_writable:
    mov edi, 43
    jmp do_exit
.Lfail_readdir_tmp_namelen:
    mov edi, 44
    jmp do_exit
.Lfail_readdir_tmp_eof:
    mov edi, 45
    jmp do_exit
.Lfail_readdir_root:
    mov edi, 46
    jmp do_exit
.Lfail_readdir_root_name:
    mov edi, 47
    jmp do_exit
.Lfail_readdir_root_kind:
    mov edi, 48
    jmp do_exit
.Lfail_readdir_file:
    mov edi, 49
    jmp do_exit
.Lfail_readdir_kernel:
    mov edi, 50
    jmp do_exit
.Lfail_create_scratch:
    mov edi, 51
    jmp do_exit
.Lfail_write_scratch:
    mov edi, 52
    jmp do_exit
.Lfail_truncate_scratch:
    mov edi, 53
    jmp do_exit
.Lfail_close_scratch:
    mov edi, 54
    jmp do_exit
.Lfail_open_scratch:
    mov edi, 55
    jmp do_exit
.Lfail_read_scratch_len:
    mov edi, 56
    jmp do_exit
.Lfail_read_scratch_bytes:
    mov edi, 57
    jmp do_exit
.Lfail_close_scratch2:
    mov edi, 58
    jmp do_exit
.Lfail_unlink_scratch:
    mov edi, 59
    jmp do_exit
.Lfail_stat_after_unlink:
    mov edi, 60
    jmp do_exit
.Lfail_unlink_again:
    mov edi, 61
    jmp do_exit
.Lfail_unlink_base:
    mov edi, 62
    jmp do_exit
.Lfail_write_done:
    mov edi, 63
    jmp do_exit
.Lfail_mkdir_work:
    mov edi, 74
    jmp do_exit
.Lfail_mkdir_again:
    mov edi, 75
    jmp do_exit
.Lfail_mkdir_base:
    mov edi, 76
    jmp do_exit
.Lfail_mkdir_no_parent:
    mov edi, 77
    jmp do_exit
.Lfail_mkdir_file_parent:
    mov edi, 78
    jmp do_exit
.Lfail_create_over_dir:
    mov edi, 79
    jmp do_exit
.Lfail_create_inner:
    mov edi, 80
    jmp do_exit
.Lfail_write_inner:
    mov edi, 81
    jmp do_exit
.Lfail_close_inner:
    mov edi, 82
    jmp do_exit
.Lfail_stat_work:
    mov edi, 83
    jmp do_exit
.Lfail_stat_work_kind:
    mov edi, 84
    jmp do_exit
.Lfail_stat_work_writable:
    mov edi, 85
    jmp do_exit
.Lfail_stat_work_children:
    mov edi, 86
    jmp do_exit
.Lfail_readdir_work:
    mov edi, 87
    jmp do_exit
.Lfail_readdir_work_name:
    mov edi, 88
    jmp do_exit
.Lfail_readdir_work_size:
    mov edi, 89
    jmp do_exit
.Lfail_rmdir_nonempty:
    mov edi, 90
    jmp do_exit
.Lfail_rmdir_file:
    mov edi, 91
    jmp do_exit
.Lfail_rmdir_tmp:
    mov edi, 92
    jmp do_exit
.Lfail_rmdir_bin:
    mov edi, 93
    jmp do_exit
.Lfail_rmdir_missing:
    mov edi, 94
    jmp do_exit
.Lfail_unlink_inner:
    mov edi, 95
    jmp do_exit
.Lfail_rmdir_work:
    mov edi, 96
    jmp do_exit
.Lfail_rmdir_again:
    mov edi, 97
    jmp do_exit
.Lfail_stat_after_rmdir:
    mov edi, 98
    jmp do_exit
.Lfail_mkdir_after_rmdir:
    mov edi, 99
    jmp do_exit
.Lfail_seek_set:
    mov edi, 64
    jmp do_exit
.Lfail_seek_read_len:
    mov edi, 65
    jmp do_exit
.Lfail_seek_read_bytes:
    mov edi, 66
    jmp do_exit
.Lfail_seek_end:
    mov edi, 67
    jmp do_exit
.Lfail_seek_cur:
    mov edi, 68
    jmp do_exit
.Lfail_seek_negative:
    mov edi, 69
    jmp do_exit
.Lfail_seek_whence:
    mov edi, 70
    jmp do_exit
.Lfail_seek_bad_fd:
    mov edi, 71
    jmp do_exit
.Lfail_seek_past_eof:
    mov edi, 72
    jmp do_exit
.Lfail_seek_eof_read:
    mov edi, 73
    jmp do_exit

.Lfail_rename_base_src:
    mov edi, 100
    jmp do_exit
.Lfail_rename_base_dst:
    mov edi, 101
    jmp do_exit
.Lfail_rename_traversal:
    mov edi, 102
    jmp do_exit
.Lfail_rename_missing:
    mov edi, 103
    jmp do_exit
.Lfail_rename_dst_exists:
    mov edi, 104
    jmp do_exit
.Lfail_rename_same:
    mov edi, 105
    jmp do_exit
.Lfail_rename_no_parent:
    mov edi, 106
    jmp do_exit
.Lfail_rename_tmp:
    mov edi, 107
    jmp do_exit
.Lfail_rename_into_itself:
    mov edi, 108
    jmp do_exit
.Lfail_rename_kernel_src:
    mov edi, 109
    jmp do_exit
.Lfail_rename_reserved:
    mov edi, 110
    jmp do_exit
.Lfail_rename_note_into_work:
    mov edi, 111
    jmp do_exit
.Lfail_stat_old_note_gone:
    mov edi, 112
    jmp do_exit
.Lfail_stat_moved_note:
    mov edi, 113
    jmp do_exit
.Lfail_stat_moved_note_size:
    mov edi, 114
    jmp do_exit
.Lfail_rename_note_back:
    mov edi, 115
    jmp do_exit
.Lfail_create_inner2:
    mov edi, 116
    jmp do_exit
.Lfail_write_inner2:
    mov edi, 117
    jmp do_exit
.Lfail_close_inner2:
    mov edi, 118
    jmp do_exit
.Lfail_rename_work_moved:
    mov edi, 119
    jmp do_exit
.Lfail_stat_moved_inner:
    mov edi, 120
    jmp do_exit
.Lfail_stat_moved_inner_size:
    mov edi, 121
    jmp do_exit
.Lfail_stat_work_gone:
    mov edi, 122
    jmp do_exit
.Lfail_rename_moved_back:
    mov edi, 123
    jmp do_exit
.Lfail_unlink_inner2:
    mov edi, 124
    jmp do_exit

# do_exit(edi=status) -> !: public Exit(status).
do_exit:
    mov eax, 1
    syscall
.Lpark:
    jmp .Lpark

    .section .rodata, "a"
expect_argv0:
    .ascii "fs-tool"
    .balign 8
ro_out:
    .skip 32
msg_start:
    .ascii "fs-tool: writable ramfs + stat/readdir checks\n"
msg_start_end:
msg_done:
    .ascii "fs-tool done: create/write/read/seek/stat/readdir/truncate/unlink/mkdir/rmdir/rename + refusals verified\n"
msg_done_end:
note_text:
    .ascii "hello from writable ramfs\n"
note_text_end:
scratch_text:
    .ascii "abcdef"
expect_note_name:
    .ascii "note.txt"
expect_bin_name:
    .ascii "bin"
path_note:
    .asciz "/tmp/note.txt"
path_scratch:
    .asciz "/tmp/scratch.txt"
path_tmp:
    .asciz "/tmp"
path_root:
    .asciz "/"
path_bin:
    .asciz "/bin"
path_motd:
    .asciz "/etc/motd"
path_unknown:
    .asciz "/no/such/file"
path_traversal:
    .asciz "/tmp/../etc/motd"
path_traversal2:
    .asciz "/etc/../etc/motd"
path_work:
    .asciz "/tmp/work"
path_inner:
    .asciz "/tmp/work/inner.txt"
path_etc_x:
    .asciz "/etc/x"
path_nope:
    .asciz "/tmp/nope"
path_nope_x:
    .asciz "/tmp/nope/x"
path_note_sub:
    .asciz "/tmp/note.txt/sub"
path_tmp_x:
    .asciz "/tmp/x"
path_work_sub:
    .asciz "/tmp/work/sub"
path_work_note:
    .asciz "/tmp/work/note.txt"
path_moved:
    .asciz "/tmp/moved"
path_moved_inner:
    .asciz "/tmp/moved/inner.txt"
expect_inner_name:
    .ascii "inner.txt"

    .section .bss, "aw", @nobits
    .balign 8
stat_buf:
    .skip 32
dir_buf:
    .skip 96
read_buf:
    .skip 128
