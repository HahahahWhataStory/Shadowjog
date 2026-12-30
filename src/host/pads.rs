//! Controllers which XInput does not see: the DualSense and the Steam
//! Controller of 2026, read directly, and any other pad through DirectInput. A
//! thread of their own does the reading, as looking for new devices can take
//! longer than a frame.
use super::input::{State, further};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::{BOOL, GUID, Interface, PCWSTR, Result};

/// Next to the held buttons: the controller is there.
const CONNECTED: u64 = 1 << 16;
/// The device can be read. A wireless receiver may have no controller.
const OPEN: u64 = 1 << 17;
const TICK: Duration = Duration::from_millis(4);
const SCAN: Duration = Duration::from_secs(1);

/// The held buttons in the low bits, and the right stick in the upper half.
fn pack(state: &State) -> u64 {
    let [x, y] = [state.right_x, state.right_y].map(|v| u64::from(v as u16));
    y << 48 | x << 32 | CONNECTED | u64::from(state.buttons())
}
fn right(packed: u64) -> [i16; 2] {
    [(packed >> 32) as i16, (packed >> 48) as i16]
}
/// Both together: all buttons, and the stick pushed further.
fn join(a: u64, b: u64) -> u64 {
    let stick = if further(right(a), right(b)) == right(a) {
        a
    } else {
        b
    };
    stick >> 32 << 32 | u64::from(a as u32 | b as u32)
}

/// What is held on all of these controllers together.
pub struct Others {
    held: Arc<AtomicU64>,
    /// Counts the times that the game asked.
    asked: Arc<AtomicU32>,
    /// Strength of the light motor, and of the heavy one in the upper half.
    motors: Arc<AtomicU32>,
}
impl Others {
    /// DirectInput wants a window of this process.
    pub fn start(window: *mut std::ffi::c_void) -> Self {
        let others = Self {
            held: Default::default(),
            asked: Default::default(),
            motors: Default::default(),
        };
        let (held, asked) = (others.held.clone(), others.asked.clone());
        let motors = others.motors.clone();
        let window = window as isize;
        let thread = std::thread::Builder::new().name("gamepads".into());
        if let Err(e) = thread.spawn(move || run(HWND(window as _), &held, &asked, &motors)) {
            eprintln!("Gamepads: {e}")
        }
        others
    }
    pub fn connected(&self) -> bool {
        self.held.load(Relaxed) & CONNECTED != 0
    }
    pub fn held(&self) -> u16 {
        self.asked.fetch_add(1, Relaxed);
        self.held.load(Relaxed) as u16
    }
    /// The heavy and the light motor, until told otherwise. Pads on DirectInput
    /// stay still.
    pub fn rumble(&self, [heavy, light]: [u16; 2]) {
        self.motors
            .store(u32::from(heavy) << 16 | u32::from(light), Relaxed)
    }
    /// Position of the right stick.
    pub fn right(&self) -> [i16; 2] {
        right(self.held.load(Relaxed))
    }
}

struct Pad {
    /// Of the device, in lower case.
    path: String,
    source: Source,
    /// Whether there ever was a controller.
    seen: bool,
}
enum Source {
    Native(Arc<AtomicU64>),
    DirectInput {
        device: IDirectInputDevice8W,
        /// Whether each stick has been at rest. Until then its position may be
        /// no more than a default, or it is no stick but a throttle.
        centred: [bool; 2],
    },
}
impl Source {
    /// None once the device is gone.
    fn read(&mut self) -> Option<u64> {
        match self {
            Self::Native(shared) => {
                let value = shared.load(Relaxed);
                (value & OPEN != 0).then_some(value & !OPEN)
            }
            Self::DirectInput { device, centred } => {
                let mut state = poll(device)
                    .or_else(|_| {
                        // SAFETY: the device has its data format.
                        unsafe { device.Acquire() }?;
                        poll(device)
                    })
                    .ok()?;
                for (stick, centred) in [&mut state.left, &mut state.right].into_iter().zip(centred)
                {
                    *centred |= stick.iter().all(|v| v.abs() < 8000);
                    if !*centred {
                        *stick = [0; 2]
                    }
                }
                Some(pack(&state.convert()))
            }
        }
    }
}

fn run(window: HWND, out: &AtomicU64, asked: &Arc<AtomicU32>, motors: &Arc<AtomicU32>) {
    let input = direct_input()
        .inspect_err(|e| eprintln!("DirectInput: {e}"))
        .ok();
    let mut pads: Vec<Pad> = Vec::new();
    let mut attached = Vec::new();
    let mut checked: Option<Instant> = None;
    // Look twice after each change, as a new device may not be ready at once.
    let mut looks = 2;
    loop {
        if checked.is_none_or(|t| t.elapsed() >= SCAN) {
            checked = Some(Instant::now());
            let now = devices();
            if now != attached {
                attached = now;
                looks = 2
            }
            if looks > 0 {
                looks -= 1;
                find_native(&attached, asked, motors, &mut pads);
                if let Some(input) = &input {
                    find(input, window, &mut pads)
                }
            }
        }
        let mut held = 0;
        pads.retain_mut(|pad| match pad.source.read() {
            Some(buttons) => {
                pad.seen |= buttons & CONNECTED != 0;
                held = join(held, buttons);
                true
            }
            None => {
                // Do not try forever what never worked.
                if pad.seen {
                    looks = 2
                }
                false
            }
        });
        out.store(held, Relaxed);
        std::thread::sleep(TICK)
    }
}

fn direct_input() -> Result<IDirectInput8W> {
    let mut input: Option<IDirectInput8W> = None;
    // SAFETY: the pointer receives the interface which the identifier names.
    unsafe {
        DirectInput8Create(
            GetModuleHandleW(None)?.into(),
            DIRECTINPUT_VERSION,
            &IDirectInput8W::IID,
            &mut input as *mut _ as _,
            None,
        )?
    };
    Ok(input.expect("DirectInput8Create succeeded"))
}

/// Paths of all HID devices, in lower case. Quick, unlike EnumDevices.
fn devices() -> Vec<String> {
    const HID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
    const PRESENT: CM_GET_DEVICE_INTERFACE_LIST_FLAGS = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut size = 0;
    // SAFETY: both calls only write to what they are given.
    let list = unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut size, &HID, PCWSTR::null(), PRESENT)
            != CR_SUCCESS
        {
            return Vec::new();
        }
        let mut list = vec![0; size as usize];
        // It fails if a device came in between. The next look will do.
        if CM_Get_Device_Interface_ListW(&HID, PCWSTR::null(), &mut list, PRESENT) != CR_SUCCESS {
            list.clear()
        }
        list
    };
    list.split(|&c| c == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf16_lossy(path).to_ascii_lowercase())
        .collect()
}

fn find(input: &IDirectInput8W, window: HWND, pads: &mut Vec<Pad>) {
    unsafe extern "system" fn add(
        found: *mut DIDEVICEINSTANCEW,
        list: *mut std::ffi::c_void,
    ) -> BOOL {
        // SAFETY: DirectInput passes a valid record, and the list given below.
        unsafe { (*list.cast::<Vec<DIDEVICEINSTANCEW>>()).push(*found) };
        true.into()
    }
    let mut found: Vec<DIDEVICEINSTANCEW> = Vec::new();
    // SAFETY: the callback only runs during the call, while the list exists.
    let result = unsafe {
        input.EnumDevices(
            DI8DEVCLASS_GAMECTRL,
            Some(add),
            &mut found as *mut _ as _,
            DIEDFL_ATTACHEDONLY,
        )
    };
    if let Err(e) = result {
        eprintln!("DirectInput: {e}")
    }
    for d in found {
        // Wheels, pedals and the like rest in positions that would hold a
        // direction. Many simple pads call themselves joysticks.
        let kind = d.dwDevType & 0xff;
        if [
            DI8DEVTYPE_GAMEPAD,
            DI8DEVTYPE_JOYSTICK,
            DI8DEVTYPE_1STPERSON,
        ]
        .contains(&kind)
            && let Ok(Some(pad)) = open(input, window, &d, pads)
        {
            pads.push(pad)
        }
    }
}

/// Properties are numbers in place of pointers, as with MAKEDIPROP.
const RANGE: *const GUID = 4 as _;
const GUID_AND_PATH: *const GUID = 12 as _;

fn header<T>() -> DIPROPHEADER {
    DIPROPHEADER {
        dwSize: size_of::<T>() as u32,
        dwHeaderSize: size_of::<DIPROPHEADER>() as u32,
        dwObj: 0,
        dwHow: DIPH_DEVICE,
    }
}

/// None for a controller that XInput reads, or that is open already.
fn open(
    input: &IDirectInput8W,
    window: HWND,
    d: &DIDEVICEINSTANCEW,
    pads: &[Pad],
) -> Result<Option<Pad>> {
    let mut device = None;
    // SAFETY: the identifier comes from EnumDevices.
    unsafe { input.CreateDevice(&d.guidInstance, &mut device, None)? };
    let device: IDirectInputDevice8W = device.expect("CreateDevice succeeded");
    let mut place = DIPROPGUIDANDPATH {
        diph: header::<DIPROPGUIDANDPATH>(),
        guidClass: GUID::zeroed(),
        wszPath: [0; 260],
    };
    // SAFETY: the header gives the size of the whole record.
    unsafe { device.GetProperty(GUID_AND_PATH, &mut place as *mut _ as _)? };
    let end = place.wszPath.iter().position(|&c| c == 0).unwrap_or(260);
    let path = String::from_utf16_lossy(&place.wszPath[..end]).to_ascii_lowercase();
    if path.contains("ig_") || pads.iter().any(|p| p.path == path) {
        return Ok(None);
    }
    let mut objects = Joystick::objects();
    let mut format = DIDATAFORMAT {
        dwSize: size_of::<DIDATAFORMAT>() as u32,
        dwObjSize: size_of::<DIOBJECTDATAFORMAT>() as u32,
        dwFlags: DIDF_ABSAXIS,
        dwDataSize: size_of::<Joystick>() as u32,
        dwNumObjs: objects.len() as u32,
        rgodf: objects.as_mut_ptr(),
    };
    let mut range = DIPROPRANGE {
        diph: header::<DIPROPRANGE>(),
        lMin: -32768,
        lMax: 32767,
    };
    // SAFETY: the format describes Joystick and is copied during the call. The
    // header gives the size of the range. The window is open.
    unsafe {
        device.SetDataFormat(&mut format)?;
        device.SetCooperativeLevel(window, DISCL_BACKGROUND | DISCL_NONEXCLUSIVE)?;
        // A pad without axes has no range.
        let _ = device.SetProperty(RANGE, &mut range as *mut _ as _);
        device.Acquire()?;
    }
    Ok(Some(Pad {
        path,
        source: Source::DirectInput {
            device,
            centred: [false; 2],
        },
        seen: false,
    }))
}

/// What DirectInput fills in, as told by objects().
#[repr(C)]
#[derive(Default)]
struct Joystick {
    left: [i32; 2],
    right: [i32; 2],
    hat: u32,
    buttons: [u8; 12],
}
impl Joystick {
    /// Parts that a pad lacks stay 0.
    fn objects() -> [DIOBJECTDATAFORMAT; 17] {
        const OPTIONAL: u32 = 0x8000_0000;
        std::array::from_fn(|i| {
            let (pguid, offset, kind): (*const GUID, _, _) = match i {
                0 => (&GUID_XAxis, std::mem::offset_of!(Self, left), DIDFT_AXIS),
                1 => (
                    &GUID_YAxis,
                    std::mem::offset_of!(Self, left) + 4,
                    DIDFT_AXIS,
                ),
                // Where most pads have their right stick.
                2 => (&GUID_ZAxis, std::mem::offset_of!(Self, right), DIDFT_AXIS),
                3 => (
                    &GUID_RzAxis,
                    std::mem::offset_of!(Self, right) + 4,
                    DIDFT_AXIS,
                ),
                4 => (&GUID_POV, std::mem::offset_of!(Self, hat), DIDFT_POV),
                _ => (
                    std::ptr::null(),
                    std::mem::offset_of!(Self, buttons) + i - 5,
                    DIDFT_BUTTON,
                ),
            };
            DIOBJECTDATAFORMAT {
                pguid,
                dwOfs: offset as u32,
                dwType: kind | DIDFT_ANYINSTANCE | OPTIONAL,
                dwFlags: 0,
            }
        })
    }
    /// Most pads number their buttons like this. For others there is the
    /// bindings menu: each of the twelve has a name to bind.
    fn convert(&self) -> State {
        const ORDER: [u16; 12] = [
            0x4000, 0x1000, 0x2000, 0x8000, // X A B Y
            0x100, 0x200, 0, 0, // LB RB, and the triggers below
            0x20, 0x10, 0x40, 0x80, // Back, Start and the sticks
        ];
        let down = |i: usize| self.buttons[i] & 0x80 != 0;
        let mut buttons = 0;
        for (i, bit) in ORDER.into_iter().enumerate() {
            if down(i) {
                buttons |= bit
            }
        }
        // Hundredths of a degree, clockwise from the top.
        if self.hat & 0xffff != 0xffff {
            buttons |= hat((self.hat + 2250) / 4500 % 8)
        }
        let axis = |v: i32| v.clamp(-32767, 32767) as i16;
        State {
            buttons,
            left_trigger: if down(6) { 255 } else { 0 },
            right_trigger: if down(7) { 255 } else { 0 },
            x: axis(self.left[0]),
            y: -axis(self.left[1]),
            right_x: axis(self.right[0]),
            right_y: -axis(self.right[1]),
            ..Default::default()
        }
    }
}

fn poll(device: &IDirectInputDevice8W) -> Result<Joystick> {
    let mut state = Joystick {
        hat: u32::MAX,
        ..Default::default()
    };
    // SAFETY: the size is that of the record, which has the device's format.
    unsafe {
        device.Poll()?;
        device.GetDeviceState(size_of::<Joystick>() as u32, &mut state as *mut _ as _)?;
    }
    Ok(state)
}

/// D-pad bits of one of eight directions, clockwise from the top.
fn hat(direction: u32) -> u16 {
    [1, 9, 8, 10, 2, 6, 4, 5]
        .get(direction as usize)
        .copied()
        .unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Model {
    DualSense,
    Steam,
}
impl Model {
    fn of(path: &str) -> Option<Self> {
        let is = |vendor: &str, product: &str| {
            // By cable or receiver, and by Bluetooth.
            path.contains(&format!("vid_{vendor}&pid_{product}"))
                || path.contains(&format!("{vendor}_pid&{product}"))
        };
        // The second is the DualSense Edge.
        if ["0ce6", "0df2"].iter().any(|p| is("054c", p)) {
            return Some(Self::DualSense);
        }
        // By cable and by Bluetooth.
        if ["1302", "1303"].iter().any(|p| is("28de", p)) {
            return Some(Self::Steam);
        }
        // Two kinds of receiver, with one interface for each controller.
        let slot = (2..=5).any(|i| path.contains(&format!("&mi_{i:02}")));
        (slot && ["1304", "1305"].iter().any(|p| is("28de", p))).then_some(Self::Steam)
    }
}

/// Pads that cannot be opened here are left to DirectInput.
fn find_native(
    paths: &[String],
    asked: &Arc<AtomicU32>,
    motors: &Arc<AtomicU32>,
    pads: &mut Vec<Pad>,
) {
    for path in paths {
        if let Some(model) = Model::of(path)
            && !pads.iter().any(|p| p.path == *path)
            && let Some(source) = native(model, path, asked.clone(), motors.clone())
        {
            pads.push(Pad {
                path: path.clone(),
                source,
                seen: false,
            })
        }
    }
}

/// Sizes of the input, output and feature reports.
fn report_sizes(file: &File) -> Option<[usize; 3]> {
    let mut data = PHIDP_PREPARSED_DATA::default();
    let mut caps = HIDP_CAPS::default();
    // SAFETY: the handle is open, and the data is freed once, after its use.
    let status = unsafe {
        if !HidD_GetPreparsedData(HANDLE(file.as_raw_handle()), &mut data) {
            return None;
        }
        let status = HidP_GetCaps(data, &mut caps);
        HidD_FreePreparsedData(data);
        status
    };
    let sizes = [
        caps.InputReportByteLength,
        caps.OutputReportByteLength,
        caps.FeatureReportByteLength,
    ];
    (status == HIDP_STATUS_SUCCESS).then_some(sizes.map(usize::from))
}

/// A read waits for the next report, so each pad gets a thread. It ends with
/// the first error, when the pad is gone.
fn native(
    model: Model,
    path: &str,
    asked: Arc<AtomicU32>,
    motors: Arc<AtomicU32>,
) -> Option<Source> {
    // Windows keeps the keyboard and mouse of a Steam Controller to itself.
    let mut file = File::open(path).ok()?;
    let [input, output, feature] = report_sizes(&file)?;
    if input == 0 {
        return None;
    }
    let shared = Arc::new(AtomicU64::new(OPEN));
    let out = shared.clone();
    let thread = std::thread::Builder::new().name("gamepad".into());
    thread
        .spawn(move || {
            let mut report = vec![0; input];
            let (mut quiet, mut last) = (None, asked.load(Relaxed));
            while let Ok(size) = file.read(&mut report) {
                let report = &report[..size];
                let state = match model {
                    Model::DualSense => decode_dualsense(report),
                    Model::Steam => decode_steam(report),
                };
                if let Some(state) = state {
                    out.store(OPEN | pack(&state), Relaxed);
                    let now = asked.load(Relaxed);
                    if model == Model::Steam
                        && now != last
                        && quiet.is_none_or(|t: Instant| t.elapsed() >= QUIET)
                    {
                        quiet = Some(Instant::now());
                        last = now;
                        silence(&file, feature)
                    }
                } else if model == Model::Steam && matches!(report, [0x46 | 0x79, 1, ..]) {
                    // The controller has left its receiver.
                    out.store(OPEN, Relaxed)
                }
            }
            out.store(0, Relaxed)
        })
        .ok()?;
    let kind = match model {
        Model::Steam => Motors::Steam,
        Model::DualSense => Motors::DualSense {
            cable: input == 64,
            edge: path.contains("0df2"),
        },
    };
    // Not every pad lets itself be written to. It then only does not rumble.
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let pad = shared.clone();
        let thread = std::thread::Builder::new().name("rumble".into());
        if let Err(e) = thread.spawn(move || drive(file, kind, output, &pad, &motors)) {
            eprintln!("Rumble: {e}")
        }
    }
    Some(Source::Native(shared))
}

/// A Steam Controller goes back to being a mouse and keyboard by itself, some
/// seconds after the last request to stop. So ask while the game is played.
const QUIET: Duration = Duration::from_secs(3);
fn silence(file: &File, size: usize) {
    // Report 1: set settings, three bytes, SETTING_LIZARD_MODE, off.
    let request = [1, 0x87, 3, 9, 0, 0];
    let mut report = vec![0; size.max(request.len())];
    report[..request.len()].copy_from_slice(&request);
    // SAFETY: the handle is open and the size is that of the report. If it
    // fails, the next request may not.
    unsafe {
        HidD_SetFeature(
            HANDLE(file.as_raw_handle()),
            report.as_ptr() as _,
            report.len() as u32,
        )
    };
}

#[derive(Clone, Copy)]
enum Motors {
    Steam,
    DualSense { cable: bool, edge: bool },
}
/// A Steam Controller stops by itself after about 50 ms.
const RESEND: Duration = Duration::from_millis(40);

/// Pass on what the motors should do, for as long as the pad is there. Writing
/// can take a while, so it must not hold up the reading.
fn drive(mut file: File, kind: Motors, size: usize, pad: &AtomicU64, motors: &AtomicU32) {
    let (mut last, mut sent, mut failed) = (0, Instant::now(), false);
    while pad.load(Relaxed) & OPEN != 0 {
        let now = motors.load(Relaxed);
        let again = failed || matches!(kind, Motors::Steam) && now != 0;
        if now != last || again && sent.elapsed() >= RESEND {
            let mut report = kind.report([(now >> 16) as u16, now as u16]);
            // Windows wants the size of the longest report.
            report.resize(report.len().max(size), 0);
            failed = file.write_all(&report).is_err();
            (last, sent) = (now, Instant::now())
        }
        std::thread::sleep(TICK)
    }
}
impl Motors {
    /// As in the drivers of SDL.
    fn report(self, [heavy, light]: [u16; 2]) -> Vec<u8> {
        match self {
            Self::Steam => {
                let ([a, b], [c, d]) = (heavy.to_le_bytes(), light.to_le_bytes());
                vec![0x80, 0, 0, 0, a, b, 0, c, d, 0]
            }
            Self::DualSense { cable, edge } => {
                let mut report = if cable { vec![2] } else { vec![0x31, 0, 0x10] };
                let start = report.len();
                report.resize(if cable { 48 } else { 74 }, 0);
                // Motors in place of sound. The older way, which every DualSense
                // knows, is twice as strong.
                let (flags, shift) = if edge { (2, 8) } else { (3, 9) };
                report[start] = flags;
                report[start + 2] = (light >> shift) as u8;
                report[start + 3] = (heavy >> shift) as u8;
                if edge {
                    report[start + 38] = 4
                }
                if !cable {
                    let sum = crc32([0xa2].iter().chain(&report));
                    report.extend(sum.to_le_bytes())
                }
                report
            }
        }
    }
}
fn crc32<'a>(bytes: impl Iterator<Item = &'a u8>) -> u32 {
    !bytes.fold(u32::MAX, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            sum >> 1 ^ if sum & 1 != 0 { 0xedb8_8320 } else { 0 }
        })
    })
}

/// The layout is that of TritonMTUNoQuat_t in SDL. The reports by cable, by
/// Bluetooth and with newer firmware only differ after the sticks.
fn decode_steam(report: &[u8]) -> Option<State> {
    if !matches!(report.first()?, 0x42 | 0x45 | 0x47) || report.len() < 18 {
        return None;
    }
    let short = |at: usize| i16::from_le_bytes([report[at], report[at + 1]]);
    let held = u32::from_le_bytes(report[2..6].try_into().unwrap());
    let mut buttons = 0;
    for (bit, button) in [
        (0, 0x1000), // A
        (1, 0x2000), // B
        (2, 0x4000), // X
        (3, 0x8000), // Y
        (5, 0x80),   // Right stick
        (6, 0x10),   // Start
        (9, 0x200),  // R1
        (10, 2),     // D-pad
        (11, 8),
        (12, 4),
        (13, 1),
        (14, 0x20),  // Back
        (15, 0x40),  // Left stick
        (19, 0x100), // L1
    ] {
        if held & (1 << bit) != 0 {
            buttons |= button
        }
    }
    let trigger = |at| (short(at).max(0) >> 7) as u8;
    Some(State {
        buttons,
        left_trigger: trigger(6),
        right_trigger: trigger(8),
        x: short(10),
        y: short(12),
        right_x: short(14),
        right_y: short(16),
        ..Default::default()
    })
}

fn decode_dualsense(report: &[u8]) -> Option<State> {
    // Places of the sticks, the buttons and the triggers.
    let (stick, keys, triggers) = match (report.first()?, report.len()) {
        // USB.
        (1, 64) => (1, 8, 5),
        // Bluetooth, before and after a program asked for the full report.
        (1, _) => (1, 5, 8),
        (0x31, _) => (2, 9, 6),
        _ => return None,
    };
    let pair = |at: usize| Some([*report.get(at)?, *report.get(at + 1)?]);
    let [right_x, right_y] = pair(stick + 2)?;
    let ([x, y], [face, rest], [left, right]) = (pair(stick)?, pair(keys)?, pair(triggers)?);
    let mut buttons = hat(u32::from(face & 15));
    for (byte, bit, button) in [
        (face, 0x10, 0x4000), // Square
        (face, 0x20, 0x1000), // Cross
        (face, 0x40, 0x2000), // Circle
        (face, 0x80, 0x8000), // Triangle
        (rest, 0x01, 0x100),  // L1
        (rest, 0x02, 0x200),  // R1
        (rest, 0x10, 0x20),   // Create
        (rest, 0x20, 0x10),   // Options
        (rest, 0x40, 0x40),   // L3
        (rest, 0x80, 0x80),   // R3
    ] {
        if byte & bit != 0 {
            buttons |= button
        }
    }
    let axis = |v: u8| (i16::from(v) - 128) * 255;
    Some(State {
        buttons,
        left_trigger: left,
        right_trigger: right,
        x: axis(x),
        y: -axis(y),
        right_x: axis(right_x),
        right_y: -axis(right_y),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dualsense_reports() {
        // The same state in each form: stick right, Cross, D-pad up and left,
        // Options, R2.
        let mut usb = [0; 64];
        usb[..10].copy_from_slice(&[1, 255, 128, 128, 128, 0, 255, 9, 0x27, 0x28]);
        let mut simple = [0; 78];
        simple[..10].copy_from_slice(&[1, 255, 128, 128, 128, 0x27, 0x28, 4, 0, 255]);
        let mut full = [0; 78];
        full[..11].copy_from_slice(&[0x31, 16, 255, 128, 128, 128, 0, 255, 9, 0x27, 0x28]);
        for report in [&usb[..], &simple, &simple[..10], &full] {
            assert_eq!(decode_dualsense(report).unwrap().buttons(), 0x181d);
        }
        let mut rest = usb;
        rest[..10].copy_from_slice(&[1, 126, 131, 128, 128, 0, 0, 9, 8, 0]);
        assert_eq!(decode_dualsense(&rest).unwrap().buttons(), 0);
        // The stick at the top and at the bottom.
        for (y, bit) in [(0, 1), (255, 2)] {
            rest[2] = y;
            assert_eq!(decode_dualsense(&rest).unwrap().buttons(), bit);
        }
        assert!(
            decode_dualsense(&[]).is_none()
                && decode_dualsense(&[1, 2]).is_none()
                && decode_dualsense(&[5; 64]).is_none()
        );
    }
    #[test]
    fn right_sticks() {
        // Right and up, in each report.
        let mut usb = [0; 64];
        usb[..10].copy_from_slice(&[1, 128, 128, 255, 0, 0, 0, 0, 8, 0]);
        let mut full = [0; 78];
        full[..11].copy_from_slice(&[0x31, 16, 128, 128, 255, 0, 0, 0, 0, 8, 0]);
        let mut steam = [0; 54];
        steam[0] = 0x42;
        steam[14..18].copy_from_slice(&[0xff, 0x7f, 0xff, 0x7f]);
        let joystick = Joystick {
            right: [32767, -32768],
            hat: u32::MAX,
            ..Default::default()
        };
        for state in [
            decode_dualsense(&usb).unwrap(),
            decode_dualsense(&full).unwrap(),
            decode_steam(&steam).unwrap(),
            joystick.convert(),
        ] {
            assert!(state.right_x > 32000 && state.right_y > 32000);
            assert_eq!(state.buttons(), 0);
            let packed = pack(&state);
            assert_eq!(right(packed), [state.right_x, state.right_y]);
        }
        let pad = |right_x, right_y, buttons| {
            pack(&State {
                right_x,
                right_y,
                buttons,
                ..Default::default()
            })
        };
        for (a, b) in [
            (pad(-300, 5, 1), pad(0, 9, 2)),
            (pad(0, 9, 2), pad(-300, 5, 1)),
        ] {
            assert_eq!(join(a, b), pad(-300, 5, 3));
        }
    }
    #[test]
    fn steam_reports() {
        let report = |id, held: u32, axes: [i16; 4]| {
            let mut report = [0; 54];
            report[0] = id;
            report[2..6].copy_from_slice(&held.to_le_bytes());
            for (i, v) in axes.into_iter().enumerate() {
                report[6 + 2 * i..][..2].copy_from_slice(&v.to_le_bytes())
            }
            decode_steam(&report).map(|s| s.buttons())
        };
        for id in [0x42, 0x45, 0x47] {
            assert_eq!(report(id, 0, [0; 4]), Some(0));
            assert_eq!(report(id, 1 | 1 << 14, [0; 4]), Some(0x1020));
            assert_eq!(report(id, 0, [32767, 0, 0, 0]), Some(0x400));
            assert_eq!(report(id, 0, [0, 32767, 0, 0]), Some(0x800));
            assert_eq!(report(id, 0, [0, 0, -32768, 32767]), Some(5));
            assert_eq!(report(id, 0, [0, 0, 32767, -32768]), Some(10));
        }
        // Touching the sticks, pads and grips, and what has no name.
        assert_eq!(report(0x42, 0xfff7_0190, [0; 4]), Some(0));
        let all = (0..32).fold(0, |all, i| all | report(0x42, 1 << i, [0; 4]).unwrap());
        assert_eq!(all, 0xf3ff);
        assert_eq!(report(0x43, u32::MAX, [0; 4]), None);
        assert!(decode_steam(&[]).is_none() && decode_steam(&[0x42; 17]).is_none());
    }
    #[test]
    fn rumble_reports() {
        assert_eq!(crc32(b"123456789".iter()), 0xcbf4_3926);
        let motors = [0x8001, 0x4002];
        let steam = Motors::Steam.report(motors);
        assert_eq!(steam, [0x80, 0, 0, 0, 1, 0x80, 0, 2, 0x40, 0]);
        let sense = |cable, edge| Motors::DualSense { cable, edge }.report(motors);
        let usb = sense(true, false);
        assert_eq!((usb.len(), &usb[..5]), (48, &[2, 3, 0, 0x20, 0x40][..]));
        let edge = sense(true, true);
        assert_eq!((&edge[..5], edge[39]), (&[2, 2, 0, 0x40, 0x80][..], 4));
        let air = sense(false, false);
        assert_eq!(air.len(), 78);
        assert_eq!(air[..7], [0x31, 0, 0x10, 3, 0, 0x20, 0x40]);
        // The sum over a message and its own sum is always the same.
        assert_eq!(crc32([0xa2].iter().chain(&air)), 0x2144_df1c);
    }
    #[test]
    fn models() {
        let of = |path: &str| Model::of(path);
        let (sony, steam) = (Some(Model::DualSense), Some(Model::Steam));
        assert_eq!(of(r"\\?\hid#vid_054c&pid_0ce6&mi_03#a&0#{4d}"), sony);
        assert_eq!(of(r"\\?\hid#{00001124}_vid&0002054c_pid&0df2#a#{4d}"), sony);
        assert_eq!(of(r"\\?\hid#vid_054c&pid_09cc&mi_03#a&0#{4d}"), None);
        assert_eq!(of(r"\\?\hid#vid_28de&pid_1302&mi_00&col03#a#{4d}"), steam);
        assert_eq!(
            of(r"\\?\hid#{00001812}_dev_vid&0228de_pid&1303#a#{4d}"),
            steam
        );
        assert_eq!(of(r"\\?\hid#vid_28de&pid_1304&mi_02#a#{4d}"), steam);
        assert_eq!(of(r"\\?\hid#vid_28de&pid_1304&mi_01#a#{4d}"), None);
    }
    #[test]
    fn joystick_state() {
        let pad = |x, y, hat, button: Option<usize>| {
            let mut buttons = [0; 12];
            if let Some(i) = button {
                buttons[i] = 0x80
            }
            let state = Joystick {
                left: [x, y],
                hat,
                buttons,
                ..Default::default()
            };
            state.convert().buttons()
        };
        assert_eq!(pad(0, 0, u32::MAX, None), 0);
        assert_eq!(pad(0, 0, 0xffff, None), 0);
        assert_eq!(pad(-32768, -32768, u32::MAX, None), 5);
        assert_eq!(pad(32767, 32767, u32::MAX, None), 10);
        for (i, held) in [1, 9, 8, 10, 2, 6, 4, 5].into_iter().enumerate() {
            assert_eq!(pad(0, 0, i as u32 * 4500, None), held);
        }
        assert_eq!(pad(0, 0, 35999, None), 1);
        // Every button has a name of its own.
        let all = (0..12).fold(0, |all, i| {
            let bit = pad(0, 0, u32::MAX, Some(i));
            assert_eq!(bit.count_ones(), 1);
            assert_eq!(all & bit, 0);
            all | bit
        });
        assert_eq!(all, 0xfff0);
    }
}
