//! Where some games wait for the next interrupt in a loop: in Fast mode the loop is
//! skipped to the next event, as if the processor were halted there. The table is mGBA's
//! (`src/gba/overrides.c`, by Jeffrey Pfau, under the Mozilla Public License 2.0).

/// The loop's address for the game of `code` (the cartridge header's four letters).
pub fn loop_of(code: &[u8]) -> Option<u32> {
    let at = match code {
        b"AWRE" | b"AWRP" => 0x0803_8810,
        b"AW2E" => 0x0803_6E08,
        b"AW2P" => 0x0803_719C,
        b"AFXE" => 0x0800_0428,
        b"AGFE" => 0x0801_353A,
        b"AREE" => 0x0800_032E,
        b"AZCE" => 0x0800_04E8,
        b"BSME" => 0x0800_0290,
        b"BPEJ" | b"BPEE" | b"BPEP" | b"BPEI" | b"BPES" | b"BPED" | b"BPEF" => 0x0800_08C6,
        b"AA2J" | b"AA2E" | b"AA2P" => 0x0800_052E,
        b"A3AJ" | b"A3AE" | b"A3AP" => 0x0800_2B9C,
        b"AX4J" | b"AX4E" | b"AX4P" => 0x0800_072A,
        _ => return None,
    };
    Some(at)
}
