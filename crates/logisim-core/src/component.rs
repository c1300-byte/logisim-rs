//! Component kinds, their attributes, and their port/bounds geometry.
//!
//! Geometry mirrors Logisim-Evolution exactly (see `std/gates/AbstractGate.java`,
//! `circuit/SplitterParameters.java`, `std/plexers/Multiplexer.java`, …) so that
//! wires in existing `.circ` files land on the right ports.

use std::sync::Arc;

use crate::geom::{Dir, Pt, Rect};
use crate::mem::MemImage;
use crate::subcirc::SubShape;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    And,
    Or,
    Nand,
    Nor,
    Xor,
    Xnor,
    Not,
    Buffer,
    Pin,
    Constant,
    Clock,
    Splitter,
    Tunnel,
    Probe,
    Ground,
    Power,
    Mux,
    Adder,
    DFlipFlop,
    Register,
    Led,
    Text,
    // ---- added in milestone 2
    Subcircuit,
    Rom,
    Ram,
    Subtractor,
    Multiplier,
    Divider,
    Negator,
    Comparator,
    Shifter,
    Demux,
    Decoder,
    PriorityEncoder,
    BitSelector,
    BitExtender,
    ControlledBuffer,
    ControlledInverter,
    Counter,
    JkFlipFlop,
    TFlipFlop,
    SrFlipFlop,
    Button,
    DipSwitch,
    SevenSegment,
    HexDigit,
    // ---- added in milestone 3
    ShiftRegister,
    Random,
    Keyboard,
    Tty,
    LedMatrix,
    /// A component from a library we don't implement yet. Preserved on save.
    Foreign,
}

/// RAM data-bus style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RamBus {
    /// Separate data-in and data-out ports (Logisim "bibus", the default).
    #[default]
    Separate,
    /// One bidirectional data port with an output-enable input ("bidir").
    Bidir,
    /// Separate ports, output floats when OE is low ("bibusControlled").
    SeparateControlled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortDir {
    In,
    Out,
    InOut,
}

#[derive(Clone, Debug)]
pub struct PortSpec {
    /// Offset from the component's location.
    pub off: Pt,
    pub dir: PortDir,
    pub width: u8,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SplitAppear {
    #[default]
    Left,
    Right,
    Center,
    Legacy,
}

/// Attributes for every component kind, flattened into one struct.
/// Unused fields are ignored by a given kind. Unrecognised `.circ` attributes go in `extra`.
#[derive(Clone, Debug, PartialEq)]
pub struct Attrs {
    pub facing: Dir,
    pub width: u8,
    pub label: String,
    // gates
    pub inputs: u8,
    pub size: u8,
    pub negate: u64,
    pub xor_odd: bool,
    // pin
    pub output: bool,
    // constant
    pub value: u64,
    // clock
    pub high: u32,
    pub low: u32,
    pub phase: u32,
    // splitter (width = incoming width)
    pub fanout: u8,
    /// For each incoming bit: 0 = not connected, 1..=fanout = end index.
    pub bit_end: Vec<u8>,
    pub appear: SplitAppear,
    pub spacing: u8,
    // multiplexer
    pub select: u8,
    pub select_bl: bool,
    pub enable: bool,
    // flip-flops / registers
    pub classic: bool,
    /// Trigger: rising (false,false), falling (true,false), high (false,true), low (true,true).
    pub falling: bool,
    pub level: bool,
    // plexers
    pub tristate: bool,
    pub disabled_floating: bool,
    /// Bit selector group width.
    pub group: u8,
    // arithmetic: 0 = two's complement, 1 = unsigned, 2 = signed × unsigned (multiplier)
    pub mode: u8,
    /// Shifter: 0 ll, 1 lr, 2 ar, 3 rl, 4 rr
    pub shift: u8,
    // bit extender (width = output width)
    pub in_width: u8,
    /// 0 zero, 1 one, 2 sign, 3 input
    pub ext: u8,
    /// Controlled buffer: control input on the left-hand side.
    pub control_left: bool,
    // counter
    pub max: u64,
    /// 0 wrap, 1 stay, 2 continue, 3 load
    pub on_goal: u8,
    // memory (width = data width)
    pub addr_width: u8,
    pub contents: Arc<MemImage>,
    pub bus: RamBus,
    pub async_read: bool,
    pub read_after_write: bool,
    pub clear_pin: bool,
    /// Words per memory line: 1, 2, 4 or 8 (Logisim "line").
    pub line: u8,
    /// RAM: line enables ("enables" = line) instead of byte mode.
    pub line_enables: bool,
    /// Multi-word lines may start at any address.
    pub misaligned: bool,
    /// RAM: byte-enable inputs (data wider than 8 bits, edge triggered).
    pub byte_enables: bool,
    // shift register
    pub length: u8,
    pub parallel: bool,
    // random generator
    pub seed: i64,
    // keyboard
    pub buflen: u16,
    // TTY / LED matrix
    pub rows: u8,
    pub cols: u8,
    /// LED matrix input: 0 columns, 1 rows, 2 select
    pub matrix_input: u8,
    /// LED matrix dot: 0 circle, 1 square, 2 padded square
    pub dot_shape: u8,
    /// LED matrix persistence, in clock ticks.
    pub persist: u32,
    // I/O
    pub dp: bool,
    pub bus_input: bool,
    pub count: u8,
    pub active_low: bool,
    // subcircuit
    pub circuit: String,
    /// Port layout of the referenced circuit, filled in by `Project::refresh_subcircuits`.
    pub sub: Option<Arc<SubShape>>,
    // text
    pub text: String,
    /// Foreign components: library descriptor (e.g. `#Memory`) and component name.
    pub foreign: Option<(String, String)>,
    /// Attributes we read but don't model; written back unchanged.
    pub extra: Vec<(String, String)>,
}

impl Default for Attrs {
    fn default() -> Self {
        Attrs {
            facing: Dir::East,
            width: 1,
            label: String::new(),
            inputs: 2,
            size: 50,
            negate: 0,
            xor_odd: false,
            output: false,
            value: 1,
            high: 1,
            low: 1,
            phase: 0,
            fanout: 2,
            bit_end: vec![1, 2],
            appear: SplitAppear::Left,
            spacing: 1,
            select: 1,
            select_bl: true,
            enable: false,
            classic: false,
            falling: false,
            level: false,
            tristate: false,
            disabled_floating: false,
            group: 1,
            mode: 0,
            shift: 0,
            in_width: 8,
            ext: 2,
            control_left: false,
            max: 0xff,
            on_goal: 0,
            addr_width: 8,
            contents: Arc::new(MemImage::default()),
            bus: RamBus::Separate,
            async_read: false,
            read_after_write: true,
            clear_pin: false,
            line: 1,
            line_enables: false,
            misaligned: false,
            byte_enables: false,
            length: 8,
            parallel: true,
            seed: 0,
            buflen: 32,
            rows: 8,
            cols: 32,
            matrix_input: 0,
            dot_shape: 1,
            persist: 0,
            dp: true,
            bus_input: false,
            count: 8,
            active_low: false,
            circuit: String::new(),
            sub: None,
            text: String::new(),
            foreign: None,
            extra: Vec::new(),
        }
    }
}

impl Attrs {
    /// Logisim's default bit distribution for a splitter.
    pub fn default_bit_end(fanout: u8, bits: u8) -> Vec<u8> {
        let (fanout, bits) = (fanout.max(1) as usize, bits as usize);
        if fanout >= bits {
            return (1..=bits as u8).collect();
        }
        let per = bits / fanout;
        let mut extra = bits % fanout;
        let mut out = Vec::with_capacity(bits);
        let (mut cur, mut left) = (0u8, 0usize);
        for _ in 0..bits {
            if left == 0 {
                cur += 1;
                left = per;
                if extra > 0 {
                    left += 1;
                    extra -= 1;
                }
            }
            out.push(cur);
            left -= 1;
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub kind: Kind,
    pub loc: Pt,
    pub attrs: Attrs,
}

impl Kind {
    /// Components offered in the editor palette, grouped by library.
    pub const PALETTE: &'static [(&'static str, &'static [Kind])] = &[
        (
            "Wiring",
            &[
                Kind::Pin,
                Kind::Constant,
                Kind::Clock,
                Kind::Splitter,
                Kind::Tunnel,
                Kind::Probe,
                Kind::Ground,
                Kind::Power,
                Kind::BitExtender,
            ],
        ),
        (
            "Gates",
            &[
                Kind::Not,
                Kind::Buffer,
                Kind::And,
                Kind::Or,
                Kind::Nand,
                Kind::Nor,
                Kind::Xor,
                Kind::Xnor,
                Kind::ControlledBuffer,
                Kind::ControlledInverter,
            ],
        ),
        (
            "Plexers",
            &[
                Kind::Mux,
                Kind::Demux,
                Kind::Decoder,
                Kind::PriorityEncoder,
                Kind::BitSelector,
            ],
        ),
        (
            "Arithmetic",
            &[
                Kind::Adder,
                Kind::Subtractor,
                Kind::Multiplier,
                Kind::Divider,
                Kind::Negator,
                Kind::Comparator,
                Kind::Shifter,
            ],
        ),
        (
            "Memory",
            &[
                Kind::DFlipFlop,
                Kind::TFlipFlop,
                Kind::JkFlipFlop,
                Kind::SrFlipFlop,
                Kind::Register,
                Kind::Counter,
                Kind::ShiftRegister,
                Kind::Random,
                Kind::Ram,
                Kind::Rom,
            ],
        ),
        (
            "I/O",
            &[
                Kind::Button,
                Kind::DipSwitch,
                Kind::Led,
                Kind::SevenSegment,
                Kind::HexDigit,
                Kind::LedMatrix,
                Kind::Keyboard,
                Kind::Tty,
            ],
        ),
        ("Base", &[Kind::Text]),
    ];

    pub fn is_gate(self) -> bool {
        matches!(
            self,
            Kind::And | Kind::Or | Kind::Nand | Kind::Nor | Kind::Xor | Kind::Xnor
        )
    }

    /// The `(library descriptor, component name)` used in `.circ` files.
    pub fn logisim_id(self) -> (&'static str, &'static str) {
        match self {
            Kind::And => ("#Gates", "AND Gate"),
            Kind::Or => ("#Gates", "OR Gate"),
            Kind::Nand => ("#Gates", "NAND Gate"),
            Kind::Nor => ("#Gates", "NOR Gate"),
            Kind::Xor => ("#Gates", "XOR Gate"),
            Kind::Xnor => ("#Gates", "XNOR Gate"),
            Kind::Not => ("#Gates", "NOT Gate"),
            Kind::Buffer => ("#Gates", "Buffer"),
            Kind::Pin => ("#Wiring", "Pin"),
            Kind::Constant => ("#Wiring", "Constant"),
            Kind::Clock => ("#Wiring", "Clock"),
            Kind::Splitter => ("#Wiring", "Splitter"),
            Kind::Tunnel => ("#Wiring", "Tunnel"),
            Kind::Probe => ("#Wiring", "Probe"),
            Kind::Ground => ("#Wiring", "Ground"),
            Kind::Power => ("#Wiring", "Power"),
            Kind::Mux => ("#Plexers", "Multiplexer"),
            Kind::Adder => ("#Arithmetic", "Adder"),
            Kind::DFlipFlop => ("#Memory", "D Flip-Flop"),
            Kind::Register => ("#Memory", "Register"),
            Kind::Led => ("#I/O", "LED"),
            Kind::Text => ("#Base", "Text"),
            Kind::Subcircuit => ("", ""),
            Kind::Rom => ("#Memory", "ROM"),
            Kind::Ram => ("#Memory", "RAM"),
            Kind::Subtractor => ("#Arithmetic", "Subtractor"),
            Kind::Multiplier => ("#Arithmetic", "Multiplier"),
            Kind::Divider => ("#Arithmetic", "Divider"),
            Kind::Negator => ("#Arithmetic", "Negator"),
            Kind::Comparator => ("#Arithmetic", "Comparator"),
            Kind::Shifter => ("#Arithmetic", "Shifter"),
            Kind::Demux => ("#Plexers", "Demultiplexer"),
            Kind::Decoder => ("#Plexers", "Decoder"),
            Kind::PriorityEncoder => ("#Plexers", "Priority Encoder"),
            Kind::BitSelector => ("#Plexers", "BitSelector"),
            Kind::BitExtender => ("#Wiring", "Bit Extender"),
            Kind::ControlledBuffer => ("#Gates", "Controlled Buffer"),
            Kind::ControlledInverter => ("#Gates", "Controlled Inverter"),
            Kind::Counter => ("#Memory", "Counter"),
            Kind::JkFlipFlop => ("#Memory", "J-K Flip-Flop"),
            Kind::TFlipFlop => ("#Memory", "T Flip-Flop"),
            Kind::SrFlipFlop => ("#Memory", "S-R Flip-Flop"),
            Kind::Button => ("#I/O", "Button"),
            Kind::DipSwitch => ("#I/O", "DipSwitch"),
            Kind::SevenSegment => ("#I/O", "7-Segment Display"),
            Kind::HexDigit => ("#I/O", "Hex Digit Display"),
            Kind::ShiftRegister => ("#Memory", "Shift Register"),
            Kind::Random => ("#Memory", "Random"),
            Kind::Keyboard => ("#I/O", "Keyboard"),
            Kind::Tty => ("#I/O", "TTY"),
            Kind::LedMatrix => ("#I/O", "DotMatrix"),
            Kind::Foreign => ("", ""),
        }
    }

    /// Every kind that has a Logisim library identity.
    pub const ALL: &'static [Kind] = &[
        Kind::And,
        Kind::Or,
        Kind::Nand,
        Kind::Nor,
        Kind::Xor,
        Kind::Xnor,
        Kind::Not,
        Kind::Buffer,
        Kind::Pin,
        Kind::Constant,
        Kind::Clock,
        Kind::Splitter,
        Kind::Tunnel,
        Kind::Probe,
        Kind::Ground,
        Kind::Power,
        Kind::Mux,
        Kind::Adder,
        Kind::DFlipFlop,
        Kind::Register,
        Kind::Led,
        Kind::Text,
        Kind::Rom,
        Kind::Ram,
        Kind::Subtractor,
        Kind::Multiplier,
        Kind::Divider,
        Kind::Negator,
        Kind::Comparator,
        Kind::Shifter,
        Kind::Demux,
        Kind::Decoder,
        Kind::PriorityEncoder,
        Kind::BitSelector,
        Kind::BitExtender,
        Kind::ControlledBuffer,
        Kind::ControlledInverter,
        Kind::Counter,
        Kind::JkFlipFlop,
        Kind::TFlipFlop,
        Kind::SrFlipFlop,
        Kind::Button,
        Kind::DipSwitch,
        Kind::SevenSegment,
        Kind::HexDigit,
        Kind::ShiftRegister,
        Kind::Random,
        Kind::Keyboard,
        Kind::Tty,
        Kind::LedMatrix,
    ];

    pub fn from_logisim(lib: &str, name: &str) -> Option<Kind> {
        Kind::ALL.iter().copied().find(|k| {
            let (l, n) = k.logisim_id();
            n == name && (lib.is_empty() || l == lib)
        })
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Kind::Foreign => "Unsupported component",
            Kind::Subcircuit => "Subcircuit",
            Kind::DFlipFlop => "D Flip-Flop",
            Kind::Mux => "Multiplexer",
            Kind::Demux => "Demultiplexer",
            Kind::BitSelector => "Bit Selector",
            Kind::DipSwitch => "DIP Switch",
            Kind::SevenSegment => "7-Segment Display",
            Kind::Random => "Random Generator",
            Kind::LedMatrix => "LED Matrix",
            k => k.logisim_id().1,
        }
    }

    /// Default attributes when a component is placed from the palette.
    pub fn default_attrs(self) -> Attrs {
        let mut a = Attrs::default();
        match self {
            Kind::Not => a.size = 30,
            Kind::Mux => a.size = 30,
            Kind::Tunnel | Kind::Led | Kind::SevenSegment => a.facing = Dir::West,
            Kind::Ground => a.facing = Dir::South,
            Kind::Power => a.facing = Dir::North,
            Kind::Splitter => {
                a.width = 2;
                a.bit_end = Attrs::default_bit_end(2, 2);
            }
            Kind::Adder
            | Kind::Register
            | Kind::Subtractor
            | Kind::Multiplier
            | Kind::Divider
            | Kind::Negator
            | Kind::Shifter
            | Kind::Counter
            | Kind::Rom
            | Kind::Ram
            | Kind::BitSelector => a.width = 8,
            Kind::Comparator => {
                a.width = 8;
                a.mode = 0;
            }
            Kind::BitExtender => {
                a.width = 16;
                a.in_width = 8;
                a.ext = 2;
            }
            Kind::PriorityEncoder => a.select = 3,
            Kind::Decoder => a.enable = true,
            Kind::ControlledInverter => a.size = 30,
            Kind::DipSwitch => a.facing = Dir::North,
            Kind::Text => a.text = "Text".into(),
            Kind::Random => a.width = 8,
            Kind::LedMatrix => {
                a.cols = 5;
                a.rows = 7;
            }
            _ => {}
        }
        if matches!(self, Kind::Multiplier | Kind::Divider) {
            a.mode = 1;
        }
        a
    }

    pub fn is_flip_flop(self) -> bool {
        matches!(
            self,
            Kind::DFlipFlop | Kind::TFlipFlop | Kind::JkFlipFlop | Kind::SrFlipFlop
        )
    }

    pub fn is_arith_box(self) -> bool {
        matches!(
            self,
            Kind::Adder
                | Kind::Subtractor
                | Kind::Multiplier
                | Kind::Divider
                | Kind::Negator
                | Kind::Comparator
                | Kind::Shifter
                | Kind::BitExtender
        )
    }

    /// Whether the component has a classic / Logisim-Evolution `appearance` attribute.
    pub fn has_appearance(self) -> bool {
        self.is_flip_flop()
            || matches!(
                self,
                Kind::Register
                    | Kind::Counter
                    | Kind::Rom
                    | Kind::Ram
                    | Kind::ShiftRegister
                    | Kind::Random
            )
    }

    /// Whether this kind exposes a `facing` attribute.
    pub fn has_facing(self) -> bool {
        !matches!(
            self,
            Kind::Text
                | Kind::Foreign
                | Kind::SevenSegment
                | Kind::HexDigit
                | Kind::Counter
                | Kind::Rom
                | Kind::Ram
                | Kind::ShiftRegister
                | Kind::Random
                | Kind::Keyboard
                | Kind::Tty
                | Kind::LedMatrix
        ) && !self.is_flip_flop()
            && !self.is_arith_box()
    }

    pub fn has_width(self) -> bool {
        !matches!(
            self,
            Kind::Clock
                | Kind::Probe
                | Kind::Led
                | Kind::Text
                | Kind::Foreign
                | Kind::Subcircuit
                | Kind::Decoder
                | Kind::PriorityEncoder
                | Kind::Button
                | Kind::DipSwitch
                | Kind::SevenSegment
                | Kind::HexDigit
                | Kind::Keyboard
                | Kind::Tty
                | Kind::LedMatrix
        ) && !self.is_flip_flop()
    }
}

/// A `wd`×`ht` box on the far side of a port at the origin, for a component facing `d`
/// (facing east = port on the east edge, box to the west). The box is never rotated.
fn beside_port(d: Dir, wd: i32, ht: i32, gap: i32) -> Rect {
    match d {
        Dir::East => Rect::new(-wd - gap, -ht / 2, wd, ht),
        Dir::West => Rect::new(gap, -ht / 2, wd, ht),
        Dir::North => Rect::new(-wd / 2, gap, wd, ht),
        Dir::South => Rect::new(-wd / 2, -ht - gap, wd, ht),
    }
}

fn reverse(d: Dir) -> Dir {
    d.cw().cw()
}

/// Logisim's `Location.translate(dir, dist, right)` from the origin.
fn translate(d: Dir, dist: i32, right: i32) -> Pt {
    match d {
        Dir::East => Pt::new(dist, right),
        Dir::West => Pt::new(-dist, -right),
        Dir::South => Pt::new(-right, dist),
        Dir::North => Pt::new(right, -dist),
    }
}

/// Width of a shifter's distance input.
pub fn shift_bits(width: u8) -> u8 {
    let mut s = 1u8;
    while (1u32 << s) < width as u32 {
        s += 1;
    }
    s
}

/// Select width of a bit selector.
pub fn bit_select_bits(width: u8, group: u8) -> u8 {
    let g = group.max(1) as i32;
    let mut groups = (width as i32 + g - 1) / g - 1;
    let mut bits = 1u8;
    if groups > 0 {
        while groups != 1 {
            groups >>= 1;
            bits += 1;
        }
    }
    bits
}

pub fn counter_symbol_width(width: u8) -> i32 {
    150 + ((width as i32 - 8) / 5) * 10
}

/// Port layout of a ROM or RAM (Logisim's `RamAppearance`). Port order:
/// address, data out…, data in…, OE, WE, clock, line enables…, byte enables…, clear.
#[derive(Clone, Copy, Debug)]
pub struct MemLayout {
    pub n_dout: usize,
    pub n_din: usize,
    pub has_oe: bool,
    pub has_we: bool,
    pub has_clk: bool,
    pub n_le: usize,
    pub n_be: usize,
    pub has_clr: bool,
    pub separate: bool,
    pub line_mode: bool,
    pub sync: bool,
    pub control_height: i32,
}

impl MemLayout {
    pub fn of(kind: Kind, a: &Attrs) -> MemLayout {
        let ram = kind == Kind::Ram;
        let line_mode = ram && a.line_enables;
        let lines = a.line.max(1) as usize;
        let separate = ram && a.bus != RamBus::Bidir;
        let sync = ram && !a.level;
        let n_dout = if !ram || line_mode { lines } else { 1 };
        let n_din = if separate { n_dout } else { 0 };
        let has_oe = ram && (!separate || !line_mode);
        let has_we = ram;
        let has_clk = ram && (sync || line_mode);
        let n_le = if line_mode && lines > 1 { lines } else { 0 };
        let n_be = if ram && !line_mode && a.byte_enables && sync && a.width >= 9 {
            (a.width as usize).div_ceil(8)
        } else {
            0
        };
        let control_height = if line_mode {
            60 + if a.classic { 0 } else { 30 } + n_le as i32 * 10
        } else if ram {
            60 + 20 + if sync { 10 } else { 0 } + n_be as i32 * 10
        } else {
            60
        };
        MemLayout {
            n_dout,
            n_din,
            has_oe,
            has_we,
            has_clk,
            n_le,
            n_be,
            has_clr: ram && a.clear_pin,
            separate,
            line_mode,
            sync,
            control_height,
        }
    }
    pub fn dout(&self, i: usize) -> usize {
        1 + i
    }
    /// Data-in port `i` (the data port itself on a bidirectional bus).
    pub fn din(&self, i: usize) -> usize {
        if self.n_din > 0 {
            1 + self.n_dout + i
        } else {
            1 + i
        }
    }
    fn after_data(&self) -> usize {
        1 + self.n_dout + self.n_din
    }
    pub fn oe(&self) -> Option<usize> {
        self.has_oe.then(|| self.after_data())
    }
    pub fn we(&self) -> Option<usize> {
        self.has_we
            .then(|| self.after_data() + self.has_oe as usize)
    }
    pub fn clk(&self) -> Option<usize> {
        self.has_clk
            .then(|| self.after_data() + self.has_oe as usize + self.has_we as usize)
    }
    pub fn le(&self, i: usize) -> usize {
        self.after_data() + self.has_oe as usize + self.has_we as usize + self.has_clk as usize + i
    }
    pub fn be(&self, i: usize) -> usize {
        self.le(self.n_le) + i
    }
    pub fn clr(&self) -> Option<usize> {
        self.has_clr.then(|| self.be(self.n_be))
    }
}

/// Character cell width of Logisim's TTY font (monospaced 11 pt).
pub const TTY_COL_WIDTH: i32 = 7;

fn port(off: Pt, dir: PortDir, width: u8, name: impl Into<String>) -> PortSpec {
    PortSpec {
        off,
        dir,
        width,
        name: name.into(),
    }
}

impl Component {
    pub fn new(kind: Kind, loc: Pt) -> Component {
        Component {
            kind,
            loc,
            attrs: kind.default_attrs(),
        }
    }

    /// Extra axis length for XOR-style gates and negated outputs.
    fn gate_axis(&self) -> i32 {
        let bonus = if matches!(self.kind, Kind::Xor | Kind::Xnor) {
            10
        } else {
            0
        };
        let neg = if matches!(self.kind, Kind::Nand | Kind::Nor | Kind::Xnor) {
            10
        } else {
            0
        };
        self.attrs.size as i32 + bonus + neg
    }

    /// Port `index` of a gate, using Logisim's input-spacing rules.
    fn gate_input_offset(&self, index: i32) -> Pt {
        let a = &self.attrs;
        let inputs = a.inputs as i32;
        let size = a.size as i32;
        let (skip_start, skip_dist, skip_lower_even) = if inputs <= 3 {
            if size < 40 {
                (-5, 10, 10)
            } else if size < 60 || inputs <= 2 {
                (-10, 20, 20)
            } else {
                (-15, 30, 30)
            }
        } else if inputs == 4 && size >= 60 {
            (-5, 20, 0)
        } else {
            (-5, 10, 10)
        };
        let dy = if inputs & 1 == 1 {
            skip_start * (inputs - 1) + skip_dist * index
        } else {
            let mut dy = skip_start * inputs + skip_dist * index;
            if index >= inputs / 2 {
                dy += skip_lower_even;
            }
            if inputs == 4 && size >= 60 {
                dy -= 10;
            }
            dy
        };
        let mut dx = self.gate_axis();
        if (a.negate >> index) & 1 == 1 {
            dx += 10;
        }
        match a.facing {
            Dir::North => Pt::new(dy, dx),
            Dir::South => Pt::new(dy, -dx),
            Dir::West => Pt::new(dx, dy),
            Dir::East => Pt::new(-dx, dy),
        }
    }

    /// Splitter end `i` (0 = combined end at the location, 1..=fanout = split ends).
    pub fn splitter_end(&self, i: u8) -> Pt {
        if i == 0 {
            return Pt::new(0, 0);
        }
        let a = &self.attrs;
        let justify = match a.appear {
            SplitAppear::Center | SplitAppear::Legacy => 0,
            SplitAppear::Right => 1,
            SplitAppear::Left => -1,
        };
        let fanout = a.fanout as i32;
        let gap = a.spacing.max(1) as i32 * 10;
        let k = i as i32 - 1;
        match a.facing {
            Dir::North | Dir::South => {
                let m = if a.facing == Dir::North { 1 } else { -1 };
                let dx0 = if justify == 0 {
                    gap * ((fanout + 1) / 2 - 1)
                } else if m * justify < 0 {
                    -10
                } else {
                    10 + gap * (fanout - 1)
                };
                Pt::new(dx0 - gap * k, -m * 20)
            }
            _ => {
                let m = if a.facing == Dir::West { -1 } else { 1 };
                let dy0 = if justify == 0 {
                    -gap * (fanout / 2)
                } else if m * justify > 0 {
                    10
                } else {
                    -(10 + gap * (fanout - 1))
                };
                Pt::new(m * 20, dy0 + gap * k)
            }
        }
    }

    /// Bits of the incoming bus routed to splitter end `e` (1-based), in order.
    pub fn splitter_bits(&self, e: u8) -> Vec<u8> {
        (0..self.attrs.width)
            .filter(|&b| self.attrs.bit_end.get(b as usize).copied() == Some(e))
            .collect()
    }

    fn mux_ports(&self) -> Vec<PortSpec> {
        let a = &self.attrs;
        let wide = a.size >= 30;
        let dir = a.facing;
        let vertical = !matches!(dir, Dir::North | Dir::South);
        let sel_mult = if a.select_bl { 1 } else { -1 };
        let inputs = 1i32 << a.select;
        let mut ps = Vec::new();
        let mut sel;
        if inputs == 2 {
            let w = if wide { 30 } else { 20 };
            let s = if wide { 20 } else { 10 };
            let (e0, e1);
            match dir {
                Dir::West => {
                    e0 = Pt::new(w, -10);
                    e1 = Pt::new(w, 10);
                    sel = Pt::new(s, sel_mult * 20);
                }
                Dir::North => {
                    e0 = Pt::new(-10, w);
                    e1 = Pt::new(10, w);
                    sel = Pt::new(sel_mult * -20, s);
                }
                Dir::South => {
                    e0 = Pt::new(-10, -w);
                    e1 = Pt::new(10, -w);
                    sel = Pt::new(sel_mult * -20, -s);
                }
                Dir::East => {
                    e0 = Pt::new(-w, -10);
                    e1 = Pt::new(-w, 10);
                    sel = Pt::new(-s, sel_mult * 20);
                }
            }
            ps.push(port(e0, PortDir::In, a.width, "in0"));
            ps.push(port(e1, PortDir::In, a.width, "in1"));
        } else {
            let w = if wide { 40 } else { 20 };
            let s = if wide { 20 } else { 10 };
            let (mut dx, mut ddx, mut dy, mut ddy) =
                (-(inputs / 2) * 10, 10, -(inputs / 2) * 10, 10);
            match dir {
                Dir::West => {
                    dx = w;
                    ddx = 0;
                    sel = Pt::new(s, sel_mult * (dy + 10 * inputs));
                }
                Dir::North => {
                    dy = w;
                    ddy = 0;
                    sel = Pt::new(sel_mult * dx, s);
                }
                Dir::South => {
                    dy = -w;
                    ddy = 0;
                    sel = Pt::new(sel_mult * dx, -s);
                }
                Dir::East => {
                    dx = -w;
                    ddx = 0;
                    sel = Pt::new(-s, sel_mult * (dy + 10 * inputs));
                }
            }
            for i in 0..inputs {
                ps.push(port(
                    Pt::new(dx, dy),
                    PortDir::In,
                    a.width,
                    format!("in{i}"),
                ));
                dx += ddx;
                dy += ddy;
            }
        }
        if !wide && !vertical && a.select_bl && inputs > 2 {
            sel = sel.add(Pt::new(-10, 0));
        } else if !wide && vertical && !a.select_bl && inputs > 2 {
            sel = sel.add(Pt::new(0, -10));
        }
        let du = dir.unit();
        let en = Pt::new(sel.x + du.x * 10, sel.y + du.y * 10);
        ps.push(port(sel, PortDir::In, a.select, "sel"));
        if a.enable {
            ps.push(port(en, PortDir::In, 1, "en"));
        }
        ps.push(port(Pt::new(0, 0), PortDir::Out, a.width, "out"));
        ps
    }

    /// Ports, with offsets relative to `loc`.
    pub fn ports(&self) -> Vec<PortSpec> {
        let a = &self.attrs;
        let w = a.width;
        let o = Pt::new(0, 0);
        let rot = |p: Pt| a.facing.rotate(p);
        match self.kind {
            k if k.is_gate() => {
                let mut v: Vec<PortSpec> = (0..a.inputs as i32)
                    .map(|i| port(self.gate_input_offset(i), PortDir::In, w, format!("in{i}")))
                    .collect();
                v.push(port(o, PortDir::Out, w, "out"));
                v
            }
            Kind::Not => vec![
                port(rot(Pt::new(-(a.size as i32), 0)), PortDir::In, w, "in"),
                port(o, PortDir::Out, w, "out"),
            ],
            Kind::Buffer => vec![
                port(rot(Pt::new(-20, 0)), PortDir::In, w, "in"),
                port(o, PortDir::Out, w, "out"),
            ],
            Kind::Pin => vec![port(
                o,
                if a.output { PortDir::In } else { PortDir::Out },
                w,
                "pin",
            )],
            Kind::Constant | Kind::Ground | Kind::Power => vec![port(o, PortDir::Out, w, "out")],
            Kind::Clock => vec![port(o, PortDir::Out, 1, "clk")],
            // width 0: adapts to whatever is attached (Logisim's BitWidth.UNKNOWN)
            Kind::Probe => vec![port(o, PortDir::In, 0, "in")],
            Kind::Led => vec![port(o, PortDir::In, 1, "in")],
            Kind::Tunnel => vec![port(o, PortDir::InOut, w, "t")],
            Kind::Splitter => {
                let mut v = vec![port(o, PortDir::InOut, w, "bus")];
                for e in 1..=a.fanout {
                    let n = self.splitter_bits(e).len() as u8;
                    v.push(port(
                        self.splitter_end(e),
                        PortDir::InOut,
                        n.max(1),
                        format!("end{e}"),
                    ));
                }
                v
            }
            Kind::Mux => self.mux_ports(),
            Kind::Adder => vec![
                port(Pt::new(-40, -10), PortDir::In, w, "a"),
                port(Pt::new(-40, 10), PortDir::In, w, "b"),
                port(o, PortDir::Out, w, "sum"),
                port(Pt::new(-20, -20), PortDir::In, 1, "cin"),
                port(Pt::new(-20, 20), PortDir::Out, 1, "cout"),
            ],
            k if k.is_flip_flop() => {
                // Order (as Logisim): data inputs, clk, Q, nQ, reset, preset.
                let names: &[&str] = match k {
                    Kind::DFlipFlop => &["D"],
                    Kind::TFlipFlop => &["T"],
                    Kind::JkFlipFlop => &["J", "K"],
                    _ => &["S", "R"],
                };
                let ins: Vec<(i32, i32)> = match (a.classic, names.len()) {
                    (true, 1) => vec![(-40, 20), (-40, 0)],
                    (true, _) => vec![(-40, 0), (-40, 20), (-40, 10)],
                    (false, 1) => vec![(-10, 10), (-10, 50)],
                    (false, _) => vec![(-10, 10), (-10, 30), (-10, 50)],
                };
                let rest = if a.classic {
                    [(0, 0), (0, 20), (-10, 30), (-30, 30)]
                } else {
                    [(50, 10), (50, 50), (20, 60), (20, 0)]
                };
                let mut v: Vec<PortSpec> = names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| port(Pt::new(ins[i].0, ins[i].1), PortDir::In, 1, *n))
                    .collect();
                let c = ins[names.len()];
                v.push(port(Pt::new(c.0, c.1), PortDir::In, 1, "clk"));
                v.push(port(Pt::new(rest[0].0, rest[0].1), PortDir::Out, 1, "Q"));
                v.push(port(Pt::new(rest[1].0, rest[1].1), PortDir::Out, 1, "nQ"));
                v.push(port(Pt::new(rest[2].0, rest[2].1), PortDir::In, 1, "R"));
                v.push(port(Pt::new(rest[3].0, rest[3].1), PortDir::In, 1, "S"));
                v
            }
            Kind::Register => {
                // Order: D, clk, clr, en, Q.
                let pts = if a.classic {
                    [(-30, 0), (-20, 20), (-10, 20), (-30, 10), (0, 0)]
                } else {
                    [(0, 30), (0, 70), (30, 90), (0, 50), (60, 30)]
                };
                vec![
                    port(Pt::new(pts[0].0, pts[0].1), PortDir::In, w, "D"),
                    port(Pt::new(pts[1].0, pts[1].1), PortDir::In, 1, "clk"),
                    port(Pt::new(pts[2].0, pts[2].1), PortDir::In, 1, "clr"),
                    port(Pt::new(pts[3].0, pts[3].1), PortDir::In, 1, "en"),
                    port(Pt::new(pts[4].0, pts[4].1), PortDir::Out, w, "Q"),
                ]
            }
            Kind::Subtractor => vec![
                port(Pt::new(-40, -10), PortDir::In, w, "a"),
                port(Pt::new(-40, 10), PortDir::In, w, "b"),
                port(o, PortDir::Out, w, "diff"),
                port(Pt::new(-20, -20), PortDir::In, 1, "bin"),
                port(Pt::new(-20, 20), PortDir::Out, 1, "bout"),
            ],
            Kind::Multiplier => vec![
                port(Pt::new(-40, -10), PortDir::In, w, "a"),
                port(Pt::new(-40, 10), PortDir::In, w, "b"),
                port(o, PortDir::Out, w, "prod"),
                port(Pt::new(-20, -20), PortDir::In, w, "cin"),
                port(Pt::new(-20, 20), PortDir::Out, w, "hi"),
            ],
            Kind::Divider => vec![
                port(Pt::new(-40, -10), PortDir::In, w, "a"),
                port(Pt::new(-40, 10), PortDir::In, w, "b"),
                port(o, PortDir::Out, w, "quot"),
                port(Pt::new(-20, -20), PortDir::In, w, "upper"),
                port(Pt::new(-20, 20), PortDir::Out, w, "rem"),
            ],
            Kind::Negator => vec![
                port(Pt::new(-40, 0), PortDir::In, w, "in"),
                port(o, PortDir::Out, w, "out"),
            ],
            Kind::Comparator => vec![
                port(Pt::new(-40, -10), PortDir::In, w, "a"),
                port(Pt::new(-40, 10), PortDir::In, w, "b"),
                port(Pt::new(0, -10), PortDir::Out, 1, "gt"),
                port(o, PortDir::Out, 1, "eq"),
                port(Pt::new(0, 10), PortDir::Out, 1, "lt"),
            ],
            Kind::Shifter => vec![
                port(Pt::new(-40, -10), PortDir::In, w, "in"),
                port(Pt::new(-40, 10), PortDir::In, shift_bits(w), "dist"),
                port(o, PortDir::Out, w, "out"),
            ],
            Kind::BitExtender => {
                let mut v = vec![
                    port(o, PortDir::Out, w, "out"),
                    port(Pt::new(-40, 0), PortDir::In, a.in_width, "in"),
                ];
                if a.ext == 3 {
                    v.push(port(Pt::new(-20, -20), PortDir::In, 1, "ext"));
                }
                v
            }
            Kind::Demux => self.demux_ports(),
            Kind::Decoder => self.decoder_ports(),
            Kind::PriorityEncoder => {
                let n = 1i32 << a.select;
                let mut v = Vec::new();
                let (enin, enout, gs);
                if matches!(a.facing, Dir::North | Dir::South) {
                    let x = -5 * n + 10;
                    let y = if a.facing == Dir::North { 40 } else { -40 };
                    for i in 0..n {
                        v.push(port(
                            Pt::new(x + 10 * i, y),
                            PortDir::In,
                            1,
                            format!("in{i}"),
                        ));
                    }
                    enin = Pt::new(x + 10 * n, y / 2);
                    enout = Pt::new(x - 10, y / 2);
                    gs = Pt::new(10, 0);
                } else {
                    let x = if a.facing == Dir::East { -40 } else { 40 };
                    let y = -5 * n + 10;
                    for i in 0..n {
                        v.push(port(
                            Pt::new(x, y + 10 * i),
                            PortDir::In,
                            1,
                            format!("in{i}"),
                        ));
                    }
                    enin = Pt::new(x / 2, y + 10 * n);
                    enout = Pt::new(x / 2, y - 10);
                    gs = Pt::new(0, 10);
                }
                v.push(port(o, PortDir::Out, a.select, "out"));
                v.push(port(enin, PortDir::In, 1, "en_in"));
                v.push(port(enout, PortDir::Out, 1, "en_out"));
                v.push(port(gs, PortDir::Out, 1, "gs"));
                v
            }
            Kind::BitSelector => {
                let (inp, sel) = match (a.facing, a.select_bl) {
                    (Dir::West, true) => ((30, 0), (10, -10)),
                    (Dir::West, false) => ((30, 0), (10, 10)),
                    (Dir::North, true) => ((0, 30), (-10, 10)),
                    (Dir::North, false) => ((0, 30), (10, 10)),
                    (Dir::South, true) => ((0, -30), (-10, -10)),
                    (Dir::South, false) => ((0, -30), (10, -10)),
                    (Dir::East, true) => ((-30, 0), (-10, 10)),
                    (Dir::East, false) => ((-30, 0), (-10, -10)),
                };
                vec![
                    port(o, PortDir::Out, a.group.max(1), "out"),
                    port(Pt::new(inp.0, inp.1), PortDir::In, w, "in"),
                    port(
                        Pt::new(sel.0, sel.1),
                        PortDir::In,
                        bit_select_bits(w, a.group),
                        "sel",
                    ),
                ]
            }
            Kind::ControlledBuffer | Kind::ControlledInverter => {
                let len = self.controlled_len();
                let d = len - 20;
                let back = reverse(a.facing);
                let right = if a.control_left { 10 } else { -10 };
                vec![
                    port(o, PortDir::Out, w, "out"),
                    port(translate(back, 20 + d, 0), PortDir::In, w, "in"),
                    port(translate(back, 10 + d, right), PortDir::In, 1, "en"),
                ]
            }
            Kind::Counter => {
                let pts = if a.classic {
                    [
                        (0, 0),
                        (-30, 0),
                        (-20, 20),
                        (-10, 20),
                        (-30, -10),
                        (-20, -20),
                        (-30, 10),
                        (0, 10),
                    ]
                } else {
                    let sw = counter_symbol_width(w);
                    let y = if w == 1 { 120 } else { 110 };
                    [
                        (sw + 40, y),
                        (0, y),
                        (0, 80),
                        (0, 20),
                        (0, 30),
                        (0, 50),
                        (0, 70),
                        (40 + sw, 50),
                    ]
                };
                let names = ["Q", "D", "clk", "clr", "load", "up", "en", "carry"];
                (0..8)
                    .map(|i| {
                        let (dir, wd) = match i {
                            0 => (PortDir::Out, w),
                            1 => (PortDir::In, w),
                            7 => (PortDir::Out, 1),
                            _ => (PortDir::In, 1),
                        };
                        port(Pt::new(pts[i].0, pts[i].1), dir, wd, names[i])
                    })
                    .collect()
            }
            Kind::Rom | Kind::Ram => {
                let m = MemLayout::of(self.kind, a);
                let y0 = m.control_height + if !a.classic && w == 1 { 10 } else { 0 };
                let width = self.offset_bounds().w;
                let short = m.line_mode && a.classic;
                let mut v = vec![port(Pt::new(0, 10), PortDir::In, a.addr_width, "A")];
                let multi = m.n_dout > 1;
                let dname = |base: &str, i: usize| {
                    if multi {
                        format!("{base}{i}")
                    } else {
                        base.to_string()
                    }
                };
                for i in 0..m.n_dout {
                    let dir = if !m.separate && self.kind == Kind::Ram {
                        PortDir::InOut
                    } else {
                        PortDir::Out
                    };
                    let name = if self.kind == Kind::Rom || !m.separate {
                        dname("D", i)
                    } else {
                        dname("Dout", i)
                    };
                    v.push(port(Pt::new(width, y0 + 10 * i as i32), dir, w, name));
                }
                for i in 0..m.n_din {
                    v.push(port(
                        Pt::new(0, y0 + 10 * i as i32),
                        PortDir::In,
                        w,
                        dname("Din", i),
                    ));
                }
                if m.has_oe {
                    v.push(port(
                        Pt::new(0, if short { 20 } else { 60 }),
                        PortDir::In,
                        1,
                        "oe",
                    ));
                }
                if m.has_we {
                    v.push(port(
                        Pt::new(0, if short { 30 } else { 50 }),
                        PortDir::In,
                        1,
                        "we",
                    ));
                }
                let base = if short { 40 } else { 70 };
                if m.has_clk {
                    let y = base + 10 * (m.n_le + m.n_be) as i32;
                    v.push(port(Pt::new(0, y), PortDir::In, 1, "clk"));
                }
                for i in 0..m.n_le {
                    v.push(port(
                        Pt::new(0, base + 10 * i as i32),
                        PortDir::In,
                        1,
                        format!("le{i}"),
                    ));
                }
                for i in 0..m.n_be {
                    let y = 70 + 10 * (m.n_be - i - 1) as i32;
                    v.push(port(Pt::new(0, y), PortDir::In, 1, format!("be{i}")));
                }
                if m.has_clr {
                    v.push(port(Pt::new(40, 0), PortDir::In, 1, "clr"));
                }
                v
            }
            Kind::ShiftRegister => {
                let len = a.length.max(1) as i32;
                let mut v = vec![];
                if a.classic {
                    let bw = self.offset_bounds().w;
                    v.push(port(Pt::new(0, 0), PortDir::In, w, "in"));
                    v.push(port(Pt::new(0, -10), PortDir::In, 1, "sh"));
                    v.push(port(Pt::new(0, 10), PortDir::In, 1, "clk"));
                    v.push(port(Pt::new(10, 20), PortDir::In, 1, "clr"));
                    v.push(port(Pt::new(bw, 0), PortDir::Out, w, "out"));
                    if a.parallel {
                        v.push(port(Pt::new(10, -20), PortDir::In, 1, "ld"));
                        for i in 0..len {
                            v.push(port(
                                Pt::new(20 + 10 * i, -20),
                                PortDir::In,
                                w,
                                format!("d{i}"),
                            ));
                            v.push(port(
                                Pt::new(20 + 10 * i, 20),
                                PortDir::Out,
                                w,
                                format!("q{i}"),
                            ));
                        }
                    }
                } else {
                    v.push(port(Pt::new(0, 80), PortDir::In, w, "in"));
                    v.push(port(Pt::new(0, 40), PortDir::In, 1, "sh"));
                    v.push(port(Pt::new(0, 50), PortDir::In, 1, "clk"));
                    v.push(port(Pt::new(0, 20), PortDir::In, 1, "clr"));
                    v.push(port(Pt::new(120, 70 + len * 20), PortDir::Out, w, "out"));
                    if a.parallel {
                        v.push(port(Pt::new(0, 30), PortDir::In, 1, "ld"));
                        for i in 0..len {
                            v.push(port(
                                Pt::new(0, 90 + i * 20),
                                PortDir::In,
                                w,
                                format!("d{i}"),
                            ));
                            if i < len - 1 {
                                v.push(port(
                                    Pt::new(120, 90 + i * 20),
                                    PortDir::Out,
                                    w,
                                    format!("q{i}"),
                                ));
                            }
                        }
                    }
                }
                v
            }
            Kind::Random => {
                let pts: [(i32, i32); 4] = if a.classic {
                    [(40, 20), (10, 40), (0, 30), (30, 40)]
                } else {
                    [(80, 80), (0, 50), (0, 40), (0, 30)]
                };
                vec![
                    port(Pt::new(pts[0].0, pts[0].1), PortDir::Out, w, "out"),
                    port(Pt::new(pts[1].0, pts[1].1), PortDir::In, 1, "clk"),
                    port(Pt::new(pts[2].0, pts[2].1), PortDir::In, 1, "next"),
                    port(Pt::new(pts[3].0, pts[3].1), PortDir::In, 1, "rst"),
                ]
            }
            Kind::Keyboard => vec![
                port(Pt::new(20, 10), PortDir::In, 1, "clr"),
                port(Pt::new(0, 0), PortDir::In, 1, "clk"),
                port(Pt::new(10, 10), PortDir::In, 1, "read"),
                port(Pt::new(130, 10), PortDir::Out, 1, "avail"),
                port(Pt::new(140, 10), PortDir::Out, 7, "data"),
            ],
            Kind::Tty => vec![
                port(Pt::new(20, 10), PortDir::In, 1, "clr"),
                port(Pt::new(0, 0), PortDir::In, 1, "clk"),
                port(Pt::new(10, 10), PortDir::In, 1, "write"),
                port(Pt::new(0, -10), PortDir::In, 7, "data"),
            ],
            Kind::LedMatrix => {
                let (rows, cols) = (a.rows.max(1) as i32, a.cols.max(1) as i32);
                let bl = a.select_bl;
                match a.matrix_input {
                    1 => (0..rows)
                        .map(|i| {
                            port(
                                Pt::new(if bl { 0 } else { cols * 10 }, 10 * i),
                                PortDir::In,
                                cols as u8,
                                format!("row{i}"),
                            )
                        })
                        .collect(),
                    2 => {
                        if rows <= 1 {
                            vec![
                                port(Pt::new(0, 0), PortDir::In, cols as u8, "cols"),
                                port(Pt::new(10 * cols, 0), PortDir::In, rows as u8, "rows"),
                            ]
                        } else {
                            let dx = if bl { 0 } else { cols * 10 };
                            vec![
                                port(Pt::new(dx, 0), PortDir::In, cols as u8, "cols"),
                                port(Pt::new(dx, 10), PortDir::In, rows as u8, "rows"),
                            ]
                        }
                    }
                    _ => (0..cols)
                        .map(|i| {
                            port(
                                Pt::new(10 * i, if bl { 0 } else { -10 * rows }),
                                PortDir::In,
                                rows as u8,
                                format!("col{i}"),
                            )
                        })
                        .collect(),
                }
            }
            Kind::Subcircuit => match &a.sub {
                Some(shape) => shape
                    .ports
                    .iter()
                    .map(|sp| {
                        let off = a.facing.rotate(shape.anchor_facing.unrotate(sp.off));
                        port(
                            off,
                            if sp.input { PortDir::In } else { PortDir::Out },
                            sp.width,
                            sp.label.clone(),
                        )
                    })
                    .collect(),
                None => vec![],
            },
            Kind::Button => vec![port(o, PortDir::Out, 1, "out")],
            Kind::DipSwitch => {
                let n = a.count as i32;
                let (cx, dx, dy) = match a.facing {
                    Dir::West => (0, 0, -10),
                    Dir::East => (0, 0, 10),
                    Dir::South => (-10 * (n + 1), 10, 0),
                    Dir::North => (0, 10, 0),
                };
                (0..n)
                    .map(|i| {
                        port(
                            Pt::new(cx + (i + 1) * dx, (i + 1) * dy),
                            PortDir::Out,
                            1,
                            format!("sw{}", i + 1),
                        )
                    })
                    .collect()
            }
            Kind::SevenSegment => {
                if a.bus_input {
                    let at = match a.facing {
                        Dir::North => Pt::new(10, 0),
                        Dir::South => Pt::new(10, 60),
                        Dir::East => Pt::new(40, 30),
                        Dir::West => Pt::new(-10, 30),
                    };
                    vec![port(at, PortDir::In, if a.dp { 8 } else { 7 }, "segs")]
                } else {
                    let pts = [
                        (20, 0),
                        (30, 0),
                        (20, 60),
                        (10, 60),
                        (0, 60),
                        (10, 0),
                        (0, 0),
                        (30, 60),
                    ];
                    let names = ["a", "b", "c", "d", "e", "f", "g", "dp"];
                    let n = if a.dp { 8 } else { 7 };
                    (0..n)
                        .map(|i| port(Pt::new(pts[i].0, pts[i].1), PortDir::In, 1, names[i]))
                        .collect()
                }
            }
            Kind::HexDigit => {
                let mut v = vec![port(o, PortDir::In, 4, "hex")];
                if a.dp {
                    v.push(port(Pt::new(20, 0), PortDir::In, 1, "dp"));
                }
                v
            }
            _ => vec![],
        }
    }

    fn demux_ports(&self) -> Vec<PortSpec> {
        let a = &self.attrs;
        let n = 1i32 << a.select;
        let sm = if a.select_bl { 1 } else { -1 };
        let mut v = Vec::new();
        let sel;
        if n == 2 {
            let (e0, e1, s) = match a.facing {
                Dir::West => ((-30, -10), (-30, 10), (-20, sm * 20)),
                Dir::North => ((-10, -30), (10, -30), (sm * -20, -20)),
                Dir::South => ((-10, 30), (10, 30), (sm * -20, 20)),
                Dir::East => ((30, -10), (30, 10), (20, sm * 20)),
            };
            v.push(port(Pt::new(e0.0, e0.1), PortDir::Out, a.width, "out0"));
            v.push(port(Pt::new(e1.0, e1.1), PortDir::Out, a.width, "out1"));
            sel = Pt::new(s.0, s.1);
        } else {
            let (mut dx, mut ddx, mut dy, mut ddy) = (-(n / 2) * 10, 10, -(n / 2) * 10, 10);
            let s;
            match a.facing {
                Dir::West => {
                    dx = -40;
                    ddx = 0;
                    s = Pt::new(-20, sm * (dy + 10 * n));
                }
                Dir::North => {
                    dy = -40;
                    ddy = 0;
                    s = Pt::new(sm * dx, -20);
                }
                Dir::South => {
                    dy = 40;
                    ddy = 0;
                    s = Pt::new(sm * dx, 20);
                }
                Dir::East => {
                    dx = 40;
                    ddx = 0;
                    s = Pt::new(20, sm * (dy + 10 * n));
                }
            }
            for i in 0..n {
                v.push(port(
                    Pt::new(dx, dy),
                    PortDir::Out,
                    a.width,
                    format!("out{i}"),
                ));
                dx += ddx;
                dy += ddy;
            }
            sel = s;
        }
        let u = a.facing.unit();
        v.push(port(sel, PortDir::In, a.select, "sel"));
        if a.enable {
            v.push(port(
                Pt::new(sel.x - 10 * u.x, sel.y - 10 * u.y),
                PortDir::In,
                1,
                "en",
            ));
        }
        v.push(port(Pt::new(0, 0), PortDir::In, a.width, "in"));
        v
    }

    fn decoder_ports(&self) -> Vec<PortSpec> {
        let a = &self.attrs;
        let n = 1i32 << a.select;
        let tr = !a.select_bl;
        let mut v = Vec::new();
        if n == 2 {
            let (e0, e1) = if matches!(a.facing, Dir::North | Dir::South) {
                let y = if a.facing == Dir::North { -10 } else { 10 };
                if tr {
                    ((-30, y), (-10, y))
                } else {
                    ((10, y), (30, y))
                }
            } else {
                let x = if a.facing == Dir::West { -10 } else { 10 };
                if tr {
                    ((x, 10), (x, 30))
                } else {
                    ((x, -30), (x, -10))
                }
            };
            v.push(port(Pt::new(e0.0, e0.1), PortDir::Out, 1, "out0"));
            v.push(port(Pt::new(e1.0, e1.1), PortDir::Out, 1, "out1"));
        } else {
            let (mut dx, ddx, mut dy, ddy);
            if matches!(a.facing, Dir::North | Dir::South) {
                dy = if a.facing == Dir::North { -20 } else { 20 };
                ddy = 0;
                dx = if tr { -10 * n } else { 0 };
                ddx = 10;
            } else {
                dx = if a.facing == Dir::West { -20 } else { 20 };
                ddx = 0;
                dy = if tr { 0 } else { -10 * n };
                ddy = 10;
            }
            for i in 0..n {
                v.push(port(Pt::new(dx, dy), PortDir::Out, 1, format!("out{i}")));
                dx += ddx;
                dy += ddy;
            }
        }
        let u = a.facing.unit();
        v.push(port(Pt::new(0, 0), PortDir::In, a.select, "sel"));
        if a.enable {
            v.push(port(Pt::new(-10 * u.x, -10 * u.y), PortDir::In, 1, "en"));
        }
        v
    }

    /// Body length of a controlled buffer / inverter along its axis.
    pub fn controlled_len(&self) -> i32 {
        if self.kind == Kind::ControlledInverter && self.attrs.size != 20 {
            30
        } else {
            20
        }
    }

    /// Absolute port locations.
    pub fn port_locs(&self) -> Vec<Pt> {
        self.ports().iter().map(|p| self.loc.add(p.off)).collect()
    }

    /// Bounding box relative to `loc`.
    pub fn offset_bounds(&self) -> Rect {
        let a = &self.attrs;
        let r = match self.kind {
            k if k.is_gate() => {
                let width = self.gate_axis();
                let height = (10 * a.inputs as i32).max(a.size as i32);
                let base = Rect::new(-width, -height / 2, width, height);
                return base.rotate(a.facing);
            }
            Kind::Not => Rect::new(-(a.size as i32), -9, a.size as i32, 18),
            Kind::Buffer => Rect::new(-20, -9, 20, 18),
            Kind::Pin | Kind::Probe => {
                // Like Logisim, the box keeps its shape and is placed beside the port.
                let cols = (a.width as i32).min(8);
                let rows = (a.width as i32 + 7) / 8;
                let wd = if a.width == 1 { 20 } else { cols * 10 + 10 };
                let ht = if a.width == 1 { 20 } else { rows * 16 + 4 };
                return beside_port(a.facing, wd, ht, 0);
            }
            Kind::Constant => {
                let digits = (a.width as i32 + 3) / 4;
                let wd = (digits * 10 + 5).max(15);
                Rect::new(-wd, -8, wd, 16)
            }
            Kind::Clock | Kind::Led => Rect::new(-20, -10, 20, 20),
            Kind::Tunnel => return beside_port(a.facing, self.tunnel_width(), 18, 0),
            Kind::Ground => Rect::new(0, -8, 14, 16),
            Kind::Power => Rect::new(0, -8, 15, 16),
            Kind::Splitter => {
                let mut r = Rect::new(0, 0, 0, 0);
                for e in 1..=a.fanout {
                    let p = self.splitter_end(e);
                    r = r.union(Rect::new(p.x, p.y, 0, 0));
                }
                return r.expand(3);
            }
            Kind::Mux => {
                let mut r = Rect::new(0, 0, 0, 0);
                for p in self.mux_ports() {
                    r = r.union(Rect::new(p.off.x, p.off.y, 0, 0));
                }
                return r.expand(5);
            }
            k if k.is_arith_box() => return Rect::new(-40, -20, 40, 40),
            k if k.is_flip_flop() => {
                return if a.classic {
                    Rect::new(-40, -10, 40, 40)
                } else {
                    Rect::new(-10, 0, 60, 60)
                }
            }
            Kind::Demux => {
                let n = 1i32 << a.select;
                if n == 2 {
                    Rect::new(0, -25, 30, 50)
                } else {
                    Rect::new(0, -(n / 2) * 10 - 10, 40, n * 10 + 20)
                }
            }
            Kind::Decoder => {
                let n = 1i32 << a.select;
                let mut rev = matches!(a.facing, Dir::West | Dir::North);
                if !a.select_bl {
                    rev = !rev;
                }
                if n == 2 {
                    let y = if rev { 0 } else { -40 };
                    Rect::new(-20, y - 5, 30, 50)
                } else {
                    let y = if rev { -10 } else { -(n * 10 + 10) };
                    Rect::new(-20, y, 40, n * 10 + 20)
                }
            }
            Kind::PriorityEncoder => {
                let n = 1i32 << a.select;
                let (offs, len) = (-5 * n, 10 * n + 10);
                return match a.facing {
                    Dir::North => Rect::new(offs, 0, len, 40),
                    Dir::South => Rect::new(offs, -40, len, 40),
                    Dir::West => Rect::new(0, offs, 40, len),
                    Dir::East => Rect::new(-40, offs, 40, len),
                };
            }
            Kind::BitSelector => Rect::new(-30, -15, 30, 30),
            Kind::ControlledBuffer | Kind::ControlledInverter => {
                let w = self.controlled_len();
                Rect::new(-w, -10, w, 20)
            }
            Kind::Counter => {
                return if a.classic {
                    Rect::new(-30, -20, 30, 40)
                } else {
                    let rows_per = if a.width <= 8 {
                        1
                    } else if a.width <= 32 {
                        4
                    } else {
                        8
                    };
                    let rows = (a.width as i32 + rows_per - 1) / rows_per;
                    Rect::new(0, 0, counter_symbol_width(a.width) + 40, 110 + 20 * rows)
                };
            }
            Kind::Rom => {
                return if a.classic {
                    Rect::new(0, 0, 240, 140)
                } else {
                    Rect::new(0, 0, 240, 60 + 20 * a.width as i32)
                };
            }
            Kind::Ram => {
                let m = MemLayout::of(self.kind, a);
                let le_len = (m.n_le as i32 + 1) * 10;
                return if a.classic {
                    Rect::new(0, 0, 240, m.control_height + le_len.max(64))
                } else {
                    let xoff = if m.separate { 40 } else { 50 };
                    Rect::new(
                        0,
                        0,
                        200 + xoff,
                        m.control_height + (a.width as i32 * 20).max(le_len),
                    )
                };
            }
            Kind::ShiftRegister => {
                let len = a.length.max(1) as i32;
                return if a.classic {
                    if a.parallel {
                        Rect::new(0, -20, 20 + 10 * len, 40)
                    } else {
                        Rect::new(0, -20, 30, 40)
                    }
                } else {
                    Rect::new(0, 0, 120, 80 + 20 * len)
                };
            }
            Kind::Random => {
                return if a.classic {
                    Rect::new(0, 0, 40, 40)
                } else {
                    Rect::new(0, 0, 80, 90)
                };
            }
            Kind::Keyboard => return Rect::new(0, -15, 145, 25),
            Kind::Tty => {
                let wd = (12 + a.cols.max(1) as i32 * TTY_COL_WIDTH).max(30);
                let ht = (12 + a.rows.max(1) as i32 * 15).max(30);
                return Rect::new(0, 10 - ht, wd, ht);
            }
            Kind::LedMatrix => {
                let (rows, cols) = (a.rows.max(1) as i32, a.cols.max(1) as i32);
                return match a.matrix_input {
                    1 => Rect::new(0, -5, 10 * cols, 10 * rows),
                    2 if rows == 1 => Rect::new(0, -5, 10 * cols, 10 * rows),
                    2 => Rect::new(0, -5 * rows + 5, 10 * cols, 10 * rows),
                    _ => Rect::new(-5, -10 * rows, 10 * cols, 10 * rows),
                };
            }
            Kind::Subcircuit => {
                return match &a.sub {
                    Some(shape) => {
                        let b = shape.body;
                        let p0 = shape.anchor_facing.unrotate(Pt::new(b.x, b.y));
                        let p1 = shape.anchor_facing.unrotate(Pt::new(b.x + b.w, b.y + b.h));
                        let r = Rect::from_pts(a.facing.rotate(p0), a.facing.rotate(p1));
                        r
                    }
                    None => Rect::new(-20, -20, 40, 40),
                };
            }
            Kind::Button => Rect::new(-20, -10, 20, 20),
            Kind::DipSwitch => {
                let r = Rect::new(0, 0, (a.count as i32 + 1) * 10, 40);
                // defined for north-facing; rotate north → facing
                let p0 = Dir::North.unrotate(Pt::new(r.x, r.y));
                let p1 = Dir::North.unrotate(Pt::new(r.x + r.w, r.y + r.h));
                return Rect::from_pts(a.facing.rotate(p0), a.facing.rotate(p1));
            }
            Kind::SevenSegment => return Rect::new(-5, 0, 40, 60),
            Kind::HexDigit => return Rect::new(-15, -60, 40, 60),
            Kind::Register => {
                return if a.classic {
                    Rect::new(-30, -20, 30, 40)
                } else {
                    Rect::new(0, 0, 60, 90)
                }
            }
            Kind::Text => {
                let wd = (a.text.chars().count() as i32 * 7).max(10);
                return Rect::new(-wd / 2, -8, wd, 16);
            }
            _ => return Rect::new(-20, -20, 40, 40),
        };
        r.rotate(a.facing)
    }

    /// Width of a tunnel's label box (including its pointed tip).
    pub fn tunnel_width(&self) -> i32 {
        (self.attrs.label.chars().count() as i32 * 7 + 16).max(24)
    }

    pub fn bounds(&self) -> Rect {
        self.offset_bounds().translate(self.loc)
    }

    /// Short human-readable name for netlists and HDL (label if set).
    pub fn label_or(&self, fallback: &str) -> String {
        if self.attrs.label.is_empty() {
            fallback.to_string()
        } else {
            self.attrs.label.clone()
        }
    }

    /// Bring dependent attributes back in sync after an edit (e.g. splitter bit map).
    pub fn normalize(&mut self) {
        let a = &mut self.attrs;
        a.width = a.width.clamp(1, 64);
        a.inputs = a.inputs.clamp(2, 64);
        a.select = a.select.clamp(1, 5);
        a.fanout = a.fanout.clamp(1, 64);
        a.high = a.high.max(1);
        a.low = a.low.max(1);
        a.in_width = a.in_width.clamp(1, 64);
        a.addr_width = a.addr_width.clamp(2, 24);
        a.group = a.group.clamp(1, a.width.max(1));
        a.count = a.count.clamp(1, 32);
        a.length = a.length.clamp(1, 64);
        a.buflen = a.buflen.clamp(1, 256);
        if !matches!(a.line, 1 | 2 | 4 | 8) {
            a.line = 1;
        }
        if self.kind == Kind::Tty {
            a.rows = a.rows.clamp(1, 48);
            a.cols = a.cols.clamp(1, 120);
        }
        if self.kind == Kind::LedMatrix {
            a.rows = a.rows.clamp(1, 64);
            a.cols = a.cols.clamp(1, 64);
            a.matrix_input = a.matrix_input.min(2);
        }
        if self.kind == Kind::PriorityEncoder {
            a.select = a.select.clamp(1, 5);
        }
        if self.kind == Kind::Counter {
            a.max &= crate::value::mask(a.width);
        }
        if self.kind == Kind::Splitter {
            if a.bit_end.len() != a.width as usize || a.bit_end.iter().any(|&e| e > a.fanout) {
                a.bit_end = Attrs::default_bit_end(a.fanout, a.width);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn and_gate_ports_match_logisim() {
        let c = Component::new(Kind::And, Pt::new(100, 100));
        let locs = c.port_locs();
        assert_eq!(
            locs,
            vec![Pt::new(50, 80), Pt::new(50, 120), Pt::new(100, 100)]
        );
        let mut x = Component::new(Kind::Xor, Pt::new(0, 0));
        x.attrs.inputs = 3;
        assert_eq!(x.ports()[0].off, Pt::new(-60, -20));
        assert_eq!(x.ports()[2].off, Pt::new(-60, 20));
    }

    #[test]
    fn splitter_default_ends() {
        let s = Component::new(Kind::Splitter, Pt::new(150, 80));
        let l = s.port_locs();
        assert_eq!(l[1], Pt::new(170, 60));
        assert_eq!(l[2], Pt::new(170, 70));
        assert_eq!(Attrs::default_bit_end(3, 8), vec![1, 1, 1, 2, 2, 2, 3, 3]);
    }

    #[test]
    fn mux_default_ports() {
        let m = Component::new(Kind::Mux, Pt::new(0, 0));
        let p = m.ports();
        assert_eq!(p[0].off, Pt::new(-30, -10));
        assert_eq!(p[1].off, Pt::new(-30, 10));
        assert_eq!(p[2].off, Pt::new(-20, 20));
    }
}
