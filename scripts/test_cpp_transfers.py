#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Exercise the native std boundary on 64-bit little-endian macOS/Linux."""
from argparse import ArgumentParser
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
import os
import re
import subprocess
import sys

from stdlib_docs import ROOT, SOURCE, declarations


# A fixture specifies the public symbol, concrete type, input expression,
# compiler ABI dimensions, native reader, native writer and Corbo check.
def program(case, needs_binding):
    symbol, ty, initial, size, align, read, write, check = case
    use = "use " + symbol + ";" if symbol != "std::Vector" else ""
    use += IMPORTS.get(symbol, "")
    cleanup = "" if ty in ("Timer", "HashMap<u8,u8>") else "values.drop_last(); if !values.is_empty() {return 4;}"
    setup, end, extra, native = f"let source = {initial};", "return receive(values);", "", "@c++"
    if ty in ("Args", "File", "Channel<i64>"):
        extra = f"""
fn main() i64 {{
    match {initial} {{
        Ok(input) => {{return exchange(input);}},
        Err(error) => {{return 8;}}
    }}
}}
"""
        setup = ""
        if ty == "File":
            cleanup = ""
            setup = "let saved:i64=0; {"
            native = '@c++(includes={"fcntl.h","unistd.h","errno.h","sys/stat.h"})'
            end = """if receive(values)!=42 {return 9;}
    }
    let closed = false;
    unchecked { @c++(includes={"fcntl.h","errno.h","unistd.h"}) {
        ${closed}=::fcntl(${saved},F_GETFD)==-1 && errno==EBADF;
        if(!${closed}) ::close(${saved});
    } }
    if !closed {return 10;}
    return 42;"""
        if ty == "Channel<i64>":
            native = '@c++(includes={"corbo/sync.hpp"})'
            setup = "let saved:usize=0; {"
            cleanup = ""
            end = """if receive(values)!=42 {return 9;}
    }
    unchecked { @c++(includes={"corbo/sync.hpp"}) {
        auto* observer=reinterpret_cast<corbo_sync::Channel*>(${saved});
        if(observer->owners.load()!=1 || !observer->closed)std::abort();
        observer->release();
    } }
    return 42;"""
        if "asyn::File" in symbol:
            extra = extra.replace("fn main()", "async fn task()") + """
fn main() i64 { let h=babi::spawn(task()); return h.join(); }
"""
        if "unix" in symbol:
            extra = extra.replace("    match", """    let path=Path::new();
    path.bytes.push(109); path.bytes.push(97); path.bytes.push(105); path.bytes.push(110);
    path.bytes.push(46); path.bytes.push(99); path.bytes.push(114); path.bytes.push(98);
    path.bytes.push(0);
    match""")
    entry = f"exchange(source: {ty})" if extra else "main()"
    # A pointer supplied by addrof can belong to a different home stack.
    # Only the region fixtures need the local descriptor's position binding.
    bind = ""
    if needs_binding:
        bind = f"[[maybe_unused]] auto in=corbo_address_import(s,reinterpret_cast<uintptr_t>(${{q}}),{size},{align});"
    return f"""use std::Vector;
{use}
#(datastack:region_size=64K)
fn inspect(value: {ty}) i64 {{
    {check}
    return 0;
}}
fn receive(values: Vector<{ty}>) i64 {{
    if values.len()!=1 {{return 1;}}
    {{
        let value := values[0];
        if inspect(value) != 0 {{return 2;}}
    }}
    {cleanup}
    return 42;
}}
fn {entry} i64 {{
    if {ty}::SIZE != {size} {{return 6;}}
    if {ty}::ALIGN != {align} {{return 7;}}
    {setup}
    let values = Vector<{ty}>::new();
    unchecked {{
        let p = addrof(values);
        let q = addrof(source);
        {native} {{
            auto* s = runtime.context.workspace;
            const auto* input=static_cast<const uint8_t*>(${{q}});
            {bind}
            const auto check32 = [&](uint64_t at, uint32_t expected) {{
                uint32_t n;
                std::memcpy(&n,input+at,4);
                if(n!=expected) std::abort();
            }};
            const auto check64 = [&](uint64_t at, uint64_t expected) {{
                uint64_t n;
                std::memcpy(&n,input+at,8);
                if(n!=expected) std::abort();
            }};
            (void)check32; (void)check64;
            {read}

            auto d = corbo_address_import(s,reinterpret_cast<uintptr_t>(${{p}}),16,8);
            auto slot = corbo_position_prepare(s,d,0,{size},{align});
            auto put32 = [&](uint64_t at, uint32_t x) {{
                std::memcpy(corbo_address_access(slot.stack,slot.address,at,4,4), &x,4);
            }};
            auto put64 = [&](uint64_t at, uint64_t x) {{
                std::memcpy(corbo_address_access(slot.stack,slot.address,at,8,8), &x,8);
            }};
            (void)put32; (void)put64;
            {write}
            commit_backing(s,binding_ref({{s,d}}),slot,1,{size});
        }}
    }}
    {end}
}}
{extra}"""


def run(case, needs_binding, compiler, work, env):
    key = case[0]
    directory = work / key.replace("::", "_")
    directory.mkdir(exist_ok=True)
    (directory / "main.crb").write_text(program(case, needs_binding))
    cmds = [[compiler, "build", "main.crb", "-o", "client"], ["./client"]]
    for cmd, expected in zip(cmds, [0, 42]):
        try:
            p = subprocess.run(cmd, cwd=directory, env=env, capture_output=True, timeout=420)
        except subprocess.TimeoutExpired:
            return key, "timeout"
        (directory / ("build.log" if expected == 0 else "run.log")).write_bytes(p.stdout + p.stderr)
        if p.returncode != expected:
            return key, f"{'build' if expected==0 else 'run'} {p.returncode}"
    return key, "pass"


# Module, enum, Corbo input, C++ output. Discriminants are the first two
# arms except where the variant table below specifies otherwise.
ENUMS = """
collections PoolError Full Full
compression::gzip Error InvalidParams WorkspaceTooSmall
compression::zstd Error InvalidParams WorkspaceTooSmall
crypto::aes CbcError BufferTooSmall InvalidCiphertext
crypto::aes Error LengthMismatch InputTooLong
crypto::argon2id Error InvalidParams InvalidMemory
crypto::p256 Error BufferTooSmall RandomFailed
crypto::pbkdf2 Error InvalidIterations InvalidOutputLength
crypto::pkcs8 Error InvalidPrivateKey InvalidEnvelope
crypto::random RandomError InvalidCount Os
crypto::rsa Error InvalidKey BufferTooSmall
crypto::sha256 KdfError OutputTooLong InvalidPrkLength
crypto::sha256 HashError InputTooLong InputTooLong
crypto::sha384 KdfError OutputTooLong InvalidPrkLength
crypto::sha512 HashError InputTooLong InputTooLong
crypto::x509 CertificateError BufferTooSmall InvalidCertificate
encoding::base64 Error BufferTooSmall InvalidLength
encoding::binary Error BufferTooSmall InvalidBoolean
encoding::hex Error BufferTooSmall InvalidLength
encoding::pem Error InvalidEnvelope InvalidBase64
env ArgsError InvalidUtf8 Unavailable
io FileError InvalidPath Os
io FilePerm DefaultMode Perm
io SeekFrom Start Current
io::asyn::buffered BufferedError<i64> WriteZero WriteZero
io::buffered BufferedError<i64> WriteZero WriteZero
net SocketError AddressInUse Os
net::http ParseError<i64> UnexpectedEof Read
net::http Version Http10 Http11
net::ipv4 ParseError InvalidAddress InvalidAddress
net::tls HandshakeError BufferTooSmall Transport
net::tls::keys KeyError InvalidLabel InvalidContext
net::tls::keys Traffic ClientHandshake ServerHandshake
net::tls::openssl TlsError Handshake Closed
net::tls::record Error BufferTooSmall RecordOverflow
sync::channel ChannelError InvalidCapacity Closed
sys::unix FileError InvalidPath Os
sys::win FileError InvalidPath Os
text SliceError OutOfBounds NotCharBoundary
text Utf8Error InvalidEncoding InvalidEncoding
time Error ClockFailure WaitFailure
. Option<i64> None Some
. Result<i64,i64> Ok Err
"""


def enum_cases():
    for line in ENUMS.strip().splitlines():
        module, ty, before, after = line.split()
        name = ty.split("<")[0]
        symbol = "std::" + (module + "::" if module != "." else "") + name
        size, align, old, new = 4, 4, 0, int(before != after)
        arg = ""
        if name == "BufferedError":
            size, align, old, new = 24, 8, 1, 1
        elif after == "Perm":
            size = 8
        elif after in ("Os", "Read", "Current", "Some", "Err"):
            size, align = 16, 8
            if before in ("Start", "Ok"):
                arg = "(17)"
            elif before == "InvalidPath":
                new = 2 if module == "io" else 1
            else:
                old, new = 1, 0
        check = f"if value is not {name}::{after} {{return 2;}}"
        read = f"check32(0, {old});"
        write = f"put32(0, {new});"
        if arg:
            read += " check64(8, 17);"
        if size in (8, 16):
            write += f" put{align*8}({align}, 42);"
            check = f"if value is {name}::{after}(payload) {{if payload != 42 {{return 3;}}}} else {{return 2;}}"
        yield symbol, ty, f"{ty}::{before}{arg}", size, align, read, write, check


IMPORTS = {
    "std::net::ipv4::Addr": "\nuse std::net::ipv4::SocketAddr;",
    "std::net::ipv4::SocketAddr": "\nuse std::net::ipv4::Addr;",
    "std::time::Timer": "\nuse std::time::Instant;",
    "std::time::asyn::Timer": "\nuse std::time::Instant;",
    "std::runtime::metrics::MemoryStats": "\nuse std::runtime::metrics::memory_stats;",
}


def struct_cases():
    for symbol, method in (("std::time::Duration", "as_nanos"), ("std::io::FileStats", "size")):
        ty = symbol.split("::")[ - 1]
        yield (symbol, ty, ty + "::new(17)", 8, 8, "check64(0,17);", "put64(0,42);",
               f"if value.{method}()!=42 {{return 2;}}")
    yield ("std::encoding::der::Der", "Der", "Der::new(1,17)", 16, 8,
           "check64(0,1); check64(8,17);", "put64(0,2); put64(8,42);",
           "if value.body!=2 {return 2;} if value.end!=42 {return 3;}")
    yield ("std::net::Datagram", "Datagram", "Datagram::new(17,0)", 16, 8,
           "check64(0,17); check64(8,0);", "put64(0,42); put64(8,0);",
           "if value.count()!=42 {return 2;}")
    yield ("std::net::ipv4::Addr", "Addr", "Addr::new(1,2,3,4)", 4, 4,
           "check32(0,0x01020304);", "put32(0,0x7f000001);",
           "let endpoint=SocketAddr::new(value,123); if endpoint.ipv4_bits()!=2130706433 {return 2;}")
    yield ("std::net::ipv4::SocketAddr", "SocketAddr", "SocketAddr::new(Addr::new(1,2,3,4),17)", 8, 4,
           "check32(0,0x01020304); uint16_t port; std::memcpy(&port,input+4,2); if(port!=17)std::abort();",
           "put32(0,0x7f000001); port=42; std::memcpy(corbo_address_access(slot.stack,slot.address,4,2,2),&port,2);",
           "if value.port()!=42 {return 2;} if value.ipv4_bits()!=2130706433 {return 3;}")
    yield ("std::compression::stream::Cursor", "Cursor", "Cursor::new()", 48, 8,
           "check64(16,0); check32(40,0);",
           "put64(0,0); put64(8,0); put64(16,42); put64(24,42); put64(32,0); put32(40,1);",
           "if value.count!=42 {return 2;} if !value.seen {return 3;}")
    yield ("std::runtime::metrics::MemoryStats", "MemoryStats", "memory_stats()", 24, 8,
           "auto stats=corbo_memory_stats(); check64(0,stats.reserved);",
           "put64(0,stats.reserved); put64(8,stats.committed); put64(16,stats.occupied);",
           "if value.reserved()==0 {return 2;} if value.committed()>value.reserved() {return 3;}")
    for path in ("time", "time::asyn"):
        yield ("std::" + path + "::Timer", "Timer", "Timer::new(Instant::new(17))", 8, 8,
               "check64(0,17);", "put64(0,42);", read_back("u64", 42))
    yield ("std::time::Instant", "Instant", "Instant::new(17)", 8, 8,
           "check64(0,17);", "put64(0,42);", read_back("u64", 42))
    yield ("std::compression::gzip::Params", "Params", "Params::new()", 4, 4,
           "check32(0,6);", "put32(0,4);", read_back("u32", 4))
    yield ("std::compression::zstd::Params", "Params", "Params::new()", 8, 4,
           "check32(0,3);", "put32(0,4); *static_cast<uint8_t*>(corbo_address_access(slot.stack,slot.address,4,1,1))=0;", read_back("u32", 4))
    yield ("std::crypto::argon2id::Params", "Params", "Params::new(1,1)", 8, 4,
           "check32(0,1); check32(4,1);", "put32(0,4); put32(4,2);", read_back("u32", 4))


def read_back(kind, expected):
    # For opaque scalar records, re-export the acquired value to check its bytes.
    return f"""let n: {kind}=0;
    unchecked {{ let ptr=addrof(value); @c++ {{ std::memcpy(&${{n}},${{ptr}},{int(kind[1:])//8}); }} }}
    if n!={expected} {{return 2;}}"""


def region_cases():
    # Build descriptors in the newly prepared slot and attach independent storage.
    def backing(at, count, stride, fill):
        return f"""
            {{
                auto item=binding_ref(slot);
                auto field=view(slot.stack,item,{at},16,8);
                auto child=reserve_item_region(item,runtime.context.region_size,{stride},1);
                initialize_bytes(slot.stack,field,child);
                auto dst=corbo_position_prepare(slot.stack,field.address,0,{count}*{stride},{stride});
                auto* bytes=corbo_address_access(dst.stack,dst.address,0,{count}*{stride},{stride});
                {fill}
                commit_backing(slot.stack,field,dst,{count},{stride});
            }}"""
    read = """check64(8,1);
            auto first=sequence_cell(s,binding_ref({s,in}),0,1,1);
            if(load(s,first,K{8,0})!=17)std::abort();"""
    build = backing(0, 3, 1, 'std::memcpy(bytes,"abc",3);')
    yield ("std::Vector", "Vector<u8>", "Vector<u8>::new(); source.push(17)", 16, 8, read, build,
           "if value.len()!=3 {return 2;} if value[2]!=99 {return 3;} value.push(100); if value[3]!=100 {return 5;}")
    yield ("std::String", "String", 'String::new(); source.push_str("Z")', 16, 8,
           read.replace("!=17", "!=90"), build,
           "if value.len()!=3 {return 2;} let bytes=value.as_bytes(); if bytes[2]!=99 {return 3;}")
    yield ("std::collections::Pool", "Pool<u8>", "Pool<u8>::new(); source.insert(17)", 16, 8, read, build,
           "if value.len()!=3 {return 2;} let a=value.get(2); if *a!=99 {return 3;}")
    yield ("std::io::window::Window", "Window", "Window::new()", 32, 8,
           "check64(8,1024); check64(16,0); check64(24,0);",
           backing(0, 1024, 1, 'std::memset(bytes,0,1024); std::memcpy(bytes,"abc",3);') + " put64(16,0); put64(24,3);",
           "if value.end!=3 {return 2;} if value.bytes[2]!=99 {return 3;}")
    yield ("std::net::http::Headers", "Headers", "Headers::new()", 24, 8,
           "check64(8,32768); check64(16,0);",
           backing(0, 32768, 1, "std::memset(bytes,0,32768);") + " put64(16,0);",
           "if value.len()!=0 {return 2;}")
    yield ("std::collections::HashMap", "HashMap<u8,u8>", "HashMap<u8,u8>::new()", 32, 8,
           "check64(8,64); check64(24,0);",
           backing(0, 64, 8, "std::memset(bytes,0,512);") + """
            auto item=binding_ref(slot);
            auto entries=view(slot.stack,item,16,16,8);
            auto child=reserve_item_region(item,runtime.context.region_size,8,1);
            initialize_bytes(slot.stack,entries,child);""",
           "value.insert(1,42); if value.get(1) is Some(x) {if x!=42 {return 2;}} else {return 3;}")

    # Byte-for-byte transfer of standard digest outputs. Use the independent
    # hashlib empty and abc test vectors, never the input descriptor as output.
    import hashlib
    for module, hasher, ty, algorithm in [
        ("md5", "Md5", "Digest", "md5"),
        ("sha256", "Sha256", "Digest", "sha256"),
        ("sha512", "Sha384", "Digest384", "sha384"),
        ("sha512", "Sha512", "Digest512", "sha512"),
        *[("sha3", f"Sha3x{n}", f"Digest{n}", f"sha3_{n}") for n in (224, 256, 384, 512)]
    ]:
        symbol = f"std::crypto::{module}::{ty}"
        IMPORTS[symbol] = f"\nuse std::crypto::{module}::{hasher};"
        before = hashlib.new(algorithm).digest()
        after = hashlib.new(algorithm, b"abc").digest()
        count = len(after)
        read_digest = f"""check64(8,{count});
            const uint8_t expected[] = {{{','.join(map(str,before))}}};
            auto b=corbo_position_binding(s,in,0).current;
            if(std::memcmp(corbo_address_read(b.stack,b.address,0,{count},1),expected,{count}))std::abort();"""
        fill = "const uint8_t digest[] = {" + ",".join(map(str, after)) + "}; std::memcpy(bytes,digest,sizeof digest);"
        yield (symbol, ty, f"{hasher}::new().finish()", 16, 8, read_digest, backing(0, count, 1, fill),
               f"if value.len()!={count} {{return 2;}} if value.index(0)!={after[0]} {{return 3;}} "
               f"if value.index({count-1})!={after[-1]} {{return 5;}}")

    # Construct independent workspaces for empty streaming states. Only
    # initialized words cross the boundary, never a descriptor or a pointer.
    for module, ty, count, size in [
        ("crypto::md5", "Md5", 4, 40),
        ("crypto::sha256", "Sha256", 8, 48),
        ("crypto::sha512", "Sha384", 8, 56),
        ("crypto::sha512", "Sha512", 8, 56),
        ("net::tls::keys", "Transcript", 8, 48),
    ]:
        symbol = f"std::{module}::{ty}"
        IMPORTS[symbol] = "\nuse std::String;"
        read = f"""check64(8,{count}); check64(24,16); check64(32,0);
            auto words=corbo_position_binding(s,in,0).current;"""
        write = backing(0, count, 8, f"std::memcpy(bytes,corbo_address_read(words.stack,words.address,0,{count}*8,8),{count}*8);")
        write += backing(16, 16, 8, "std::memset(bytes,0,128);") + " put64(32,0);"
        if size == 48:
            write += " *static_cast<uint8_t*>(corbo_address_access(slot.stack,slot.address,40,1,1))=0;"
        if size == 56:
            write += " put64(40,0); put64(48,0);"
        check = 'let msg=String::new(); msg.push_str("abc"); let data=msg.as_bytes(); '
        if ty == "Md5":
            check += "value.update(data);"
        elif ty == "Transcript":
            check += "if value.append(data) is not Ok {return 2;} if value.digest().index(0)!=186 {return 3;}"
        else:
            check += "if value.update(data) is not Ok {return 2;}"
            if ty == "Sha256":
                check += " if value.snapshot().index(0)!=186 {return 3;}"
        yield symbol, ty, ty + "::new()", size, 8, read, write, check

    for bits, rate in [(224, 144), (256, 136), (384, 104), (512, 72)]:
        ty = f"Sha3x{bits}"
        symbol = f"std::crypto::sha3::{ty}"
        IMPORTS[symbol] = "\nuse std::String;"
        read = f"check64(8,25); check64(24,5); check64(40,25); check64(48,0); check64(56,{rate});"
        write = "".join(backing(at, n, 8, f"std::memset(bytes,0,{n}*8);") for at, n in [(0, 25), (16, 5), (32, 25)])
        yield (symbol, ty, ty + "::new()", 64, 8, read, write + f" put64(48,0); put64(56,{rate});",
               'let msg=String::new(); msg.push_str("abc"); let data=msg.as_bytes(); value.update(data);')


def extras():
    symbol = "std::env::Args"
    IMPORTS[symbol] = "\nuse std::env::args;"
    yield (symbol, "Args", "args()", 8, 8, "check64(0,process_argc);", "put64(0,process_argc);",
           "if value.len()!=1 {return 2;}")
    yield ("std::sys::net::SocketSetup", "SocketSetup", "SocketSetup::new()", 8, 8,
           "check64(0,0);", "put64(0,0);", read_back("u64", 0))
    for module in ["io", "io::asyn", "sys::unix"]:
        symbol = f"std::{module}::File"
        initial = 'File::open("main.crb",1)'
        check = "if value.stats() is not Ok {return 2;}"
        if module == "io::asyn":
            IMPORTS[symbol] = "\nuse std::babi;"
            initial = 'File::open("main.crb",1).await'
            check = read_back("u64", 0).replace("n!=0", "n<3")
        if module == "sys::unix":
            IMPORTS[symbol] = "\nstruct Path {pub bytes:[u8]; new() {}}"
            initial = 'File::open(path.bytes,0,false,4294967295)'
            check = "if value.size() is not Ok {return 2;}"
        # The outer file wrappers can have out-of-line component bindings.
        # Only the Unix leaf has a descriptor number as its ABI input.
        incoming = """int64_t fd;
            std::memcpy(&fd,input,8);
            struct stat actual, expected;
            if(fd<3 || ::fstat(fd,&actual) || ::stat("main.crb",&expected) ||
               actual.st_dev!=expected.st_dev || actual.st_ino!=expected.st_ino)std::abort();"""
        if module != "sys::unix":
            incoming = "if(!input)std::abort();"
        yield (symbol, "File", initial, 8 if module == "sys::unix" else 16, 8,
               incoming, """int out=::open("main.crb",O_RDONLY);
            if(out<3)std::abort();
            ${saved}=out;
            put64(0,out);""" + (" put64(8,0);" if module != "sys::unix" else ""), check)

    for module in ("sync::channel", "sync::asyn::channel"):
        check = "value.close();"
        if module == "sync::channel":
            check = "if value.recv() is Some(n) {if n!=42 {return 3;}} else {return 2;} value.close();"
        yield (f"std::{module}::Channel", "Channel<i64>", "Channel<i64>::open(2)", 8, 8,
               """uintptr_t incoming;
            std::memcpy(&incoming,input,8);
            if(!incoming)std::abort();
            auto* channel=reinterpret_cast<corbo_sync::Channel*>(incoming);
            if(channel->cells.size()!=2 || channel->closed)std::abort();""" if module == "sync::channel" else "if(!input)std::abort();",
               """auto* fresh=new corbo_sync::Channel(1);
            if(!fresh->send(42))std::abort();
            fresh->retain();
            ${saved}=reinterpret_cast<uintptr_t>(fresh);
            put64(0,${saved});""", check)


def inventory():
    names = set()
    for path in SOURCE.rglob("*.crb"):
        module = ("std", *path.parent.relative_to(SOURCE).parts)
        for _, signature, _ in declarations(path):
            found = re.match(r"pub (?:struct|enum) (\w+)", signature)
            if found:
                names.add("::".join((*module, found[1])))
    return sorted(names)


def sdk_probe(names, work, env):
    """Probe flat and module-qualified names. One failure must not mask another."""
    lines = ["#include <corbo/runtime.hpp>", "#include <corbo/sync.hpp>",
             "#include <corbo/vector.hpp>",
             "using corbo::Runtime; using corbo::Attachment; using corbo::Reservation;"]
    probes = {}
    for symbol in names:
        for name in sorted({symbol.split("::")[ - 1], symbol[5:]}):
            lines.append(f"namespace probe{len(lines)} {{ using ::corbo::{name}; }}")
            probes[len(lines)] = (symbol, name)
    cpp = work / "sdk.cpp"
    cpp.write_text("\n".join(lines) + "\n")
    result = subprocess.run(
        ["clang++", "-std=c++17", "-fsyntax-only", "-ferror-limit=0",
         "-fno-color-diagnostics", "-I", ROOT / "stdlib/native/runtime/include", cpp],
        env = env, text = True, capture_output = True, timeout = 60)
    (work / "sdk.log").write_text(result.stderr)
    missing = set()
    for line in result.stderr.splitlines():
        if "error:" not in line:
            continue
        match = re.match(r".*sdk\.cpp:(\d+):\d+: error: (?:no member named|use of undeclared identifier|no namespace named|'.*' is not a class, namespace, or enumeration)", line)
        if not match or int(match[1]) not in probes:
            raise RuntimeError(line)
        missing.add(int(match[1]))
    if result.returncode != int(bool(missing)):
        raise RuntimeError("SDK probe failed, see sdk.log")
    return [probes[i] for i in probes if i not in missing]


def main():
    cli = ArgumentParser(description=__doc__)
    cli.add_argument("work", type=Path, help="empty scratch directory for clients and logs")
    cli.add_argument("--compiler", type=Path, default=ROOT / "target/release/corboc")
    cli.add_argument("--jobs", type=int, default=3)
    cli.add_argument("--require-all", action="store_true", help="require bidirectional tests for every name")
    args = cli.parse_args()
    if sys.platform not in ("darwin", "linux") or sys.byteorder != "little" or sys.maxsize < 2 ** 32:
        cli.error("fixtures require little-endian 64-bit macOS or Linux")
    work = args.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        cli.error("specify an empty work directory")
    compiler = args.compiler.resolve(strict=True)
    env = dict(os.environ, CORBO_STDLIB_DIR=str(SOURCE), CORBO_CACHE_DIR=str(work / "cache"))
    names = inventory()
    declared = sdk_probe(names, work, env)
    print(f"{len(names)} public names, {len(declared)} C++ name matches", flush=True)
    for symbol, spelling in declared:
        print(f"review binding: {symbol} -> corbo::{spelling}")
    regions = list(region_cases())
    local_descriptors = {case[0] for case in regions}
    cases = [*enum_cases(), *struct_cases(), *regions, *extras()]
    # A wrapper's first word may not contain the logical nested resource.
    # Do not count an address-only input probe as a successful read.
    output_only = {"std::io::File", "std::io::asyn::File",
                   "std::sync::asyn::channel::Channel"}
    covered = {case[0] for case in cases}
    if len(covered) != len(cases) or covered.difference(names):
        raise RuntimeError(f"duplicate or unknown test case: {covered.difference(names)}")
    statuses = {name: "untested" for name in names}
    for name in names:
        if name.startswith("std::sys::win::"):
            statuses[name] = "inactive"
    active = [case for case in cases if statuses[case[0]] != "inactive"]
    # Start expensive imports early. Each client owns a separate output directory.
    active.sort(key=lambda c: "::gzip::" not in c[0] and "::tls::" not in c[0])
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        pending = [pool.submit(run, c, c[0] in local_descriptors, compiler, work, env)
                   for c in active]
        for future in as_completed(pending):
            name, status = future.result()
            if status == "pass" and name in output_only:
                status = "output-only"
            statuses[name] = status
            print(name, status, flush=True)
    (work / "results.tsv").write_text("type\tinternal ABI\n" + "".join(
        f"{name}\t{status}\n" for name, status in statuses.items()))
    passed = sum(s == "pass" for s in statuses.values())
    outputs = sum(s == "output-only" for s in statuses.values())
    print(f"{passed} bidirectional, {outputs} output only, {len(active)-passed-outputs} failed, "
          f"{len(names)-len(active)} without native clients")
    return int(passed + outputs != len(active) or (args.require_all and passed != len(names)))


if __name__ == "__main__":
    sys.exit(main())
