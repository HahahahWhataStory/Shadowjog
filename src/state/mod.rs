//! Everything the game remembers. Each part of the game has records of its own,
//! and names the value it wants: `game.get(Field::Facing(actor))`.
//!
//! Reading and writing take time on the game's clock, so that music, animation
//! and random numbers stay in step with the original. Handles of actors, tasks
//! and windows are even numbers, because scripts and saved games contain them.
pub(crate) mod inventory;
pub(crate) mod roster;
pub(crate) mod save;
pub(crate) mod tables;
use crate::Game;
use crate::assets::Place;
use crate::state::roster::Sheet;
use crate::state::save::Slot;
use crate::state::tables::Tables;
use crate::story::matrix::{self, Transfer};
use crate::story::stage::Handler;

/// Single bytes, by name.
macro_rules! bytes {
    ($store:ident $kind:ident; $($name:ident $field:ident),+ $(,)?) => {
        #[derive(Default)]
        pub(crate) struct $store { $(pub(crate) $field:u8,)+ }
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub(crate) enum $kind { $($name,)+ }
        impl $kind {
            #[allow(dead_code)]
            pub(crate) const ALL: &[Self] = &[$(Self::$name,)+];
            fn of(self, store:&mut $store)->&mut u8 {
                match self { $(Self::$name=>&mut store.$field,)+ }
            }
        }
    };
}
bytes! { Attributes Attribute;
    Body body, Magic magic, Strength strength, Reserved reserved,
    Charisma charisma, MaxHealth max_health, Firearms firearms,
    Throwing throwing, Melee melee, Computer computer,
    Leadership leadership, Negotiation negotiation,
    Powerball powerball, Heal heal, Invisibility invisibility,
    Armor armor, SummonSpirit summon_spirit, Freeze freeze,
    Sunglasses sunglasses, DermalArmor dermal_armor, WiredReflexes wired_reflexes,
}
bytes! { Bytes Byte;
    // Bit 7 for interrupts, bit 0 for the buttons.
    InterruptMode interrupt_mode,
    SoundToken sound_token, RandomSeed random_seed,
    // What the Matrix is given and hands back.
    DeckerHealth decker_health, DeckerSkill decker_skill, DeckerStorage decker_storage,
    KnownNodes known_nodes, MazeNumber maze_number, MazeKind maze_kind,
}

/// The save slot holds 64 keyword IDs followed by a 0xff terminator.
pub(crate) const KEYWORDS: usize = crate::assets::text::KEYWORDS.2 as usize + 1;
const _: () = assert!(KEYWORDS == 0x41);

/// An actor's position in quarter pixels, and its change per tick.
pub(crate) const POSITION: [fn(u32) -> Field; 3] = [Field::X, Field::Y, Field::Z];
pub(crate) const SPEED: [fn(u32) -> Field; 3] = [Field::SpeedX, Field::SpeedY, Field::SpeedZ];
/// Scratch variables that several routines share, each for its own purpose.
pub(crate) const WORK: [Field; 12] = [
    Field::Work0(0),
    Field::Work1(0),
    Field::Work2(0),
    Field::Work3(0),
    Field::Work4(0),
    Field::Work5(0),
    Field::Work6(0),
    Field::Work7(0),
    Field::Work8(0),
    Field::Work9(0),
    Field::Work10(0),
    Field::Work11(0),
];
/// Screen position of the scene, in quarter pixels.
pub(crate) const SCROLL: [Field; 2] = [Field::ScrollX(0), Field::ScrollY(0)];

/// A word with a place in the state.
pub(crate) trait Variable: Copy + std::fmt::Debug {
    /// None for a handle that no element has.
    fn of(self, state: &mut State) -> Option<&mut u16>;
    /// What the original reads for a handle that no element has.
    fn stray(self, _state: &mut State) -> u16 {
        0
    }
    /// What the original changes for a handle that no element has.
    fn stray_target(self) -> Option<Field> {
        None
    }
}

/// Groups of records: a struct for each group, an array of them, and a name for
/// each value that takes the handle of its record.
macro_rules! records {
    ($store:ident $fields:ident; $($kind:ident $group:ident [$count:literal] {
        $($name:ident $field:ident),+ $(,)?
    })+) => {
        $(
            #[derive(Clone,Copy,Default)]
            pub(crate) struct $kind { $( pub(crate) $field:u16, )+ }
        )+
        pub(crate) struct $store { $( pub(crate) $group:[$kind;$count], )+ }
        impl Default for $store {
            fn default()->Self { Self { $($group:[$kind::default();$count],)+ } }
        }
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub enum $fields { $($( $name(u32), )+)+ }
        impl $store {
            fn word(&mut self,field:$fields)->Option<&mut u16>{
                match field {$($(
                    $fields::$name(i) if i%2==0 => self.$group.get_mut(i as usize/2).map(|r|&mut r.$field),
                )+)+ _=>None }
            }
        }
    }
}
records! { Records Field;
    ServiceSlot arguments [8] { Argument value }
    // See WORK. The first ten are arguments of drawing and scene routines.
    Locals locals [1] {
        Local0 a, Local1 b, Local2 c, Local3 d,
        Local4 e, Local5 f, Local6 g, Local7 h,
        Local8 i, Local9 j,
        TextPointer text, TextBank text_bank,
        MovingActor moving, AnimationBank animation_bank,
    }
    Temporaries temporaries [1] {
        Temp0 a, Temp1 b, Temp2 c, Temp3 d,
        Temp4 e, Shapes shapes,
        CacheTile cache_tile, CacheHead cache_head,
        CacheBefore cache_before, CacheEntry cache_entry,
        NextLink next_link,
    }
    Work work [1] {
        Work0 a, Work1 b, Work2 c, Work3 d,
        Work4 e, Work5 f, Work6 g, Work7 h,
        Work8 i, Work9 j, Work10 k, Work11 l,
        WindowSet window_set,
    }
    // Bytes written in every gameplay interrupt.
    Display display [1] {
        PortraitColor portrait_color, TalkFlags talk_flags,
        Brightness brightness, MainLayers main, SubLayers sub,
        MaskedLayers masked, LineChannels lines,
    }
    DrawnActor drawn [1] { DrawnActor actor, DrawnStatus status }
    Input input [1] {
        Held held, Previous previous, Pressed pressed,
    }
    Cursor pointer [1] {
        PointerShape shape, Focus focus,
        PointerLabel label, PointerTarget target,
        Remote remote, PointerUpload upload,
        PlayerSelectable player_selectable,
    }
    CursorAxis pointer_axis [2] {
        PointerVelocity velocity, PointerPosition position,
        Grip grip, PointerOrigin origin,
    }
    Interface interface [1] {
        TopWindow top, FreeTile free_tile,
        WindowStyle style,
        ClearTiles clear_tiles, SendWindows send_windows,
        SendLine send_line, FetchTile fetch_tile,
        FirstWindow first_window, ShakeTime shake_time,
        ClearDest clear_dest, ClearSize clear_size,
        LineDest line_dest, LineSize line_size,
        MainPanel main, SubPanel sub,
        Portrait portrait, Cyberware cyberware,
        ItemDone done, MenuObject object,
        InventoryKind inventory_kind,
        MainMenu main_menu, SubMenu sub_menu, MenuHealth menu_health,
        Shortcut shortcut, CastingAllowed casting_allowed,
        SaveWindow save_window,
    }
    Message messages [4] {
        MessageWindow window, MessageTime time,
    }
    Combat combat [1] {
        CombatTrack track, CombatKarma karma, LastEnemy last, CombatEnding ending, FriendsHit friends_hit,
    }
    Enemy enemies [12] { EnemyActor actor }
    VerbLabel verb_labels [12] { VerbLabel value }
    VerbButton verb_buttons [11] { VerbButton value }
    VerbEvent verb_events [7] { VerbEvent value }
    Fade fade [1] { FadeStep step, FadeWait wait }
    MapView map [1] {
        ColumnsDirty columns_dirty, RowsDirty rows_dirty, MapBusy busy,
        ColorsPending colors_pending, ColorCount color_count, Backdrop backdrop,
        CycleCount cycle_count,
        CycleUpload cycle_upload, CycleIndex cycle_index,
        SceneReady ready,
        DepthStep depth_step, TileWithin tile_within,
    }
    StripDest strips [2] { ColumnDest column, RowDest row }
    MapPalette map_palettes [8] { MapPalette value }
    ColorCycle cycles [2] {
        CycleRate rate, CycleTime time, CycleColor color,
        CycleSize size, CycleSource source, CycleLength length,
        CycleStep step,
    }
    SpritePalettes palettes [1] { PaletteCount count, SpriteOutput output }
    PaletteQueue palette_queue [8] { PaletteQueue value }
    PaletteSlot palette_slots [70] { PaletteSlot value }
    CollisionGrid grid [1] { SceneryEnd scenery_end, SceneryLinks scenery_links }
    CollisionCell cells [256] { SceneryCell scenery, ActorCell actors }
    CollisionLink links [1072] { LinkBox target, LinkNext next }
    // Helicopter, serpent, swarm and orbiting spirits share these.
    ActorGroup group [13] { GroupMember member }
    GroupPlace group_places [3] {
        GroupCenter center, GroupGoal goal, GroupEnd end,
    }
    GroupPath group_path [1] {
        SerpentBend bend, SerpentClimb climb,
        GroupCount count, GroupTimer timer, GroupPhase phase,
        GroupRipple ripple, GroupSwing swing,
        SerpentHeading heading, SerpentPitch pitch,
        PitchGoal pitch_goal, HeadingGoal heading_goal,
        BendGoal bend_goal, ClimbGoal climb_goal, SwarmUnused swarm_unused,
        BackdropAngle backdrop_angle, Helicopter helicopter, SwayActorB sway_actor_b,
        SwayActorA sway_actor_a, HelicopterTilt tilt,
        HelicopterAngle angle, SwayA sway_a, SwayB sway_b,
    }
    SpriteTile sprites [120] { SpriteLink link }
    SpriteTransfer uploads [64] { SpriteBank bank, SpriteSource source, SpriteDest dest }
    TrailPoint trail [64] {
        TrailX x, TrailY y, TrailZ z, TrailFacing facing,
    }
    World world [1] {
        SceneRequest scene_request, SceneStop scene_stop,
        TrailHead trail_head, TrailStopped trail_stopped,
        ScrollSpeedX speed_x, ScrollSpeedY speed_y,
        SpriteTail sprite_tail, SpritesPending sprites_pending,
        PortraitPending portrait_pending,
        FreeSprites free_sprites, SpriteHead sprite_head,
        CountdownFrames countdown_frames, CountdownSeconds countdown_seconds,
        TintPhase tint_phase, MatrixRecord matrix_record,
        Head head, FreeTask free_task, Current current,
        Player player, ScrollX scroll_x, ScrollY scroll_y,
        LastActor last_actor, FrameNumber frame,
        ActiveTrack active_track, LoadedSample loaded_sample,
        EffectChannels effect_channels, StopEngine stop,
        MenuOpen menu_open, MusicSetting music_setting, LeaveEngine leave,
        ScreenEffect effect, Scene scene,
        PartyLast party_last,
    }
    Story story [1] {
        Elapsed elapsed, HelicopterTurn helicopter_turn,
        AimingWeapon aiming_weapon, AimingSpell aiming_spell,
        CloseMenus close_menus, HitTicks hit_ticks, Target target, WeaponPose weapon_pose,
        PartyAway party_away, Unknown1D8B unknown_1d8b,
        Unknown1D8D unknown_1d8d, MatrixNodes matrix_nodes,
        MenuActor menu_actor, MenuMember menu_member,
        Unknown1FEC unknown_1fec, LastTarget last_target,
    }
    Character character [1] {
        Karma karma, SpellScript spell_script,
        SpellName spell_name, SpellRank spell_rank,
        MoneyLow money_low, MoneyHigh money_high,
    }
    PhoneEntry phone [9] { PhoneNumber number }
    StoryBits bits [32] { StoryBits value }
    Progress progress [1] {
        StoryPhase phase, Standing standing,
    }
    PartyMember party [4] {
        PartyActor actor, MemberScript script, MemberObject object, Wage wage,
    }
    Task tasks [48] {
        Resume resume, Next next,
        Prev prev, Status status, Timer timer,
        Events events,
    }
    Actor actors [44] {
        Depth depth, DepthOrder depth_order, DepthOffset depth_offset,
        Palette palette, Layer layer,
        GoalX goal_x, GoalY goal_y,
        BoundLeft bound_left, BoundRight bound_right,
        BoundTop bound_top, BoundBottom bound_bottom,
        ActorHeight height, Conversation conversation,
        SpeedX speed_x, SpeedY speed_y, SpeedZ speed_z,
        X x, Y y, Z z,
        Pose pose, Sequence sequence, Repeat repeat,
        Pending pending, Facing facing, Cursor cursor,
        SpriteCount count, FirstSprite first, ActorTask task,
        Record record, Flags flags, Active active,
        Item item, Kind kind, AnimationFrame frame,
        Left left, Phase phase, Period period,
        Walk walk, Mode mode, Armor armor,
    }
    Window windows [16] {
        ActiveWindow active, Margin margin, RightMargin right,
        TextStyle style, WindowExtra extra, FrameStyle frame,
        Origin origin, Width width, Height height,
        First first, Tile tile, Size size,
        TextCursor cursor, Pixel pixel,
    }
}

/// The values of an actor that the original keeps in 22 lists of 44 words, one
/// list after another.
const ACTOR_LISTS: [fn(u32) -> Field; 22] = [
    Field::SpeedX,
    Field::SpeedY,
    Field::SpeedZ,
    Field::X,
    Field::Y,
    Field::Z,
    Field::Depth,
    Field::DepthOrder,
    Field::DepthOffset,
    Field::Pose,
    Field::Sequence,
    Field::Repeat,
    Field::Pending,
    Field::Facing,
    Field::Cursor,
    Field::Palette,
    Field::SpriteCount,
    Field::FirstSprite,
    Field::ActorTask,
    Field::Record,
    Field::Layer,
    Field::Flags,
];
const ACTOR_LIST: i32 = 2 * 44;

impl Variable for Field {
    fn of(self, state: &mut State) -> Option<&mut u16> {
        state.fields.word(self)
    }
    /// Scripts sometimes ask where nobody is, with a handle of -1 or 255. The
    /// original does not check, and finds a neighboring list. What people do
    /// then depends on it, so the answer is the same here.
    fn stray(self, state: &mut State) -> u16 {
        let (list, handle) = match self {
            Field::X(i) => (3, i),
            Field::Y(i) => (4, i),
            Field::Z(i) => (5, i),
            Field::Facing(i) => (13, i),
            _ => return 0,
        };
        let start = list * ACTOR_LIST + handle as u16 as i16 as i32;
        let mut byte = |at: i32| {
            let list = usize::try_from(at / ACTOR_LIST).ok()?;
            let i = (at % ACTOR_LIST) as u32;
            let word = state.fields.word(ACTOR_LISTS.get(list)?(i & !1))?;
            Some(word.to_le_bytes()[i as usize % 2])
        };
        u16::from_le_bytes([start, start + 1].map(|at| byte(at).unwrap_or(0)))
    }
    /// A large swarm has more members than the list. They spill into the
    /// script clock and the center of the group.
    fn stray_target(self) -> Option<Field> {
        match self {
            Field::GroupMember(26) => Some(Field::Elapsed(0)),
            Field::GroupMember(28) => Some(Field::GroupCenter(0)),
            Field::GroupMember(30) => Some(Field::GroupCenter(2)),
            _ => None,
        }
    }
}
// The Matrix.
records! { MazeRecords Maze;
    MazeObject objects [33] {
        Kind kind, Flags flags, Tile tile,
        Facing facing, TurnTo turn_to,
        StepX step_x, StepY step_y,
        PlaceX x, PlaceY y,
        Poses poses, Pose pose, Timer timer,
        Period period, Blinks blinks,
    }
    // Up to seven data nodes, by column and row.
    MazeNode nodes [7] { NodeX x, NodeY y }
    MazeText text [1] {
        SlowGlow slow_glow, FastGlow fast_glow,
        TextSpeed speed, TextLength length, TextStyle style,
        Lines lines, LinesMost lines_most,
        TextScroll scroll, TextAt at, TextWasAt was_at,
        TextWait wait, Reading reading,
        MessagesEnd messages_end, MessagesRead messages_read,
    }
    MazeGame game [1] {
        CameraX camera_x, CameraY camera_y,
        BackX back_x, BackY back_y,
        Patch patch,
        // The player's state, its timer and the timer's start.
        Doing doing, Wait wait, Pace pace,
        Enemy enemy, Warned warned,
        Queued queued,
        // Gauges: shown and real values.
        StorageSize storage_size, StorageShown storage_shown,
        Storage storage, HealthShown health_shown, Health health,
        NodesOpen nodes_open, Taken taken, Changed changed,
        Map map,
    }
}
impl Variable for Maze {
    fn of(self, state: &mut State) -> Option<&mut u16> {
        state.maze.word(self)
    }
}
// The travel films and the ending.
records! { FilmRecords Film;
    // Sprites of the ending: animation, column and row. A film keeps the
    // stop of the ferry in the first column.
    Flyer flyers [16] {
        Pose pose, Column column, Row row,
    }
    Flight flight [1] {
        // Free for each film. The ferry of films 3 and 4 moves between two
        // stops, and the credits keep their place in the text and their time.
        Count count, Time time,
        // Brightness to reach, and at the moment. A counter in the ending.
        Light light,
        HeightChange height_change, Speed speed, SpeedStep speed_step,
        SpeedGoal speed_goal, Distance distance, Number number,
    }
}
impl Variable for Film {
    fn of(self, state: &mut State) -> Option<&mut u16> {
        state.film.word(self)
    }
}

pub struct State {
    pub(crate) fields: Records,
    pub(crate) attributes: Attributes,
    bytes: Bytes,
    pub(crate) keywords: [u8; KEYWORDS],
    pub(crate) objects: crate::state::inventory::Objects,
    pub(crate) roster: crate::state::roster::Roster,
    pub(crate) boxes: crate::scene::collision::Boxes,
    maze: MazeRecords,
    film: FilmRecords,
    /// What the frame interrupt does.
    pub(crate) handler: Handler,
    /// Transfers that wait for the next interrupt of the Matrix.
    pub(crate) queue: Vec<Transfer>,
    /// The message that is being written there, and those after it.
    pub(crate) message: matrix::Message,
    pub(crate) messages: [matrix::Message; 8],
    /// The character that a menu shows.
    pub(crate) sheet: Sheet,
    places: [Option<Place>; REFS],
    pub(crate) tables: Tables,
}
impl Default for State {
    fn default() -> Self {
        Self {
            fields: Default::default(),
            attributes: Default::default(),
            bytes: Default::default(),
            keywords: [0; KEYWORDS],
            objects: Default::default(),
            roster: Default::default(),
            boxes: Default::default(),
            maze: Default::default(),
            film: Default::default(),
            handler: Handler::Blank,
            queue: vec![],
            message: matrix::Message::Found(0),
            messages: [matrix::Message::Found(0); 8],
            sheet: Sheet::Player(0),
            places: [None; REFS],
            tables: Default::default(),
        }
    }
}
impl State {
    /// Copy everything that is saved to a slot, or back from it.
    pub(crate) fn exchange(&mut self, slot: &mut Slot) {
        let f = &mut self.fields;
        slot.word(&mut 0);
        slot.word(&mut f.world[0].scene);
        slot.word(&mut f.progress[0].phase);
        slot.word(&mut f.world[0].party_last);
        f.party.iter_mut().for_each(|m| slot.word(&mut m.script));
        f.party.iter_mut().for_each(|m| slot.word(&mut m.object));
        f.party.iter_mut().for_each(|m| slot.word(&mut m.wage));
        self.objects.exchange(slot);
        f.bits.iter_mut().for_each(|b| slot.word(&mut b.value));
        let (skills, cyberware) = Attribute::ALL.split_at(SKILLS);
        for a in skills {
            slot.byte(a.of(&mut self.attributes))
        }
        let character = &mut f.character[0];
        slot.word(&mut character.money_low);
        slot.word(&mut character.money_high);
        slot.word(&mut character.karma);
        slot.word(&mut character.spell_script);
        slot.word(&mut character.spell_name);
        for a in cyberware {
            slot.byte(a.of(&mut self.attributes))
        }
        slot.attribute(&mut character.spell_rank);
        f.phone.iter_mut().for_each(|p| slot.word(&mut p.number));
        self.roster.exchange(slot);
        self.keywords.iter_mut().for_each(|k| slot.byte(k));
    }
}
/// Attributes, skills and spells come first. The others are cyberware.
pub(crate) const SKILLS: usize = 18;
/// Assets and saved games count attributes from here. Zero stands for none.
const FIRST_ATTRIBUTE: u16 = 0x3bfb;
impl Attribute {
    /// The place in `ALL` of an attribute that an asset or a saved game names.
    pub(crate) fn index_of(saved: u16) -> Option<usize> {
        let i = saved.checked_sub(FIRST_ATTRIBUTE)? as usize;
        (i < SKILLS).then_some(i)
    }
    pub(crate) fn saved(index: u16) -> u16 {
        if index == 0 {
            0
        } else {
            FIRST_ATTRIBUTE + index
        }
    }
}

/// Assets that the game is working with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ref {
    /// The picture of an actor being drawn.
    Picture,
    Scene,
    /// How far the camera may go. None lets it go anywhere.
    Limits,
    SceneBoxes,
    Triggers,
    /// Named places in a scene.
    Marks,
    /// Boxes that block the view.
    Sight,
    Portrait,
    /// The loaded instruments and songs.
    Sound,
    Backdrop,
}
const REFS: usize = 10;

impl Game<'_> {
    /// Start with empty records, as nothing is kept from an earlier visit.
    pub(crate) fn reset_maze(&mut self) {
        self.devices.memory.maze = Default::default()
    }
    pub(crate) fn reset_film(&mut self) {
        self.devices.memory.film = Default::default()
    }
    /// The asset for a purpose. There is always one but for `Ref::Limits`.
    pub(crate) fn place(&mut self, r: Ref) -> Place {
        self.devices.elapse(24);
        self.devices.memory.places[r as usize].expect("no asset chosen")
    }
    pub(crate) fn set_place(&mut self, r: Ref, place: impl Into<Place>) {
        self.devices.elapse(24);
        self.devices.memory.places[r as usize] = Some(place.into())
    }
    /// Go to another place near the last one, which takes less time.
    pub(crate) fn move_place(&mut self, r: Ref, place: Place) {
        self.devices.elapse(16);
        self.devices.memory.places[r as usize] = Some(place)
    }
    pub(crate) fn limits(&mut self) -> Option<Place> {
        self.devices.elapse(16);
        self.devices.memory.places[Ref::Limits as usize]
    }
    pub(crate) fn set_limits(&mut self, limits: Option<Place>) {
        self.devices.elapse(16);
        self.devices.memory.places[Ref::Limits as usize] = limits
    }
    pub(crate) fn byte(&mut self, b: Byte) -> u8 {
        self.devices.byte_time(|s| *b.of(&mut s.bytes))
    }
    pub(crate) fn set_byte(&mut self, b: Byte, v: u8) {
        self.devices.byte_time(|s| {
            *b.of(&mut s.bytes) = v;
            v
        });
    }
    pub(crate) fn attribute(&mut self, a: Attribute) -> u8 {
        self.devices.byte_time(|s| *a.of(&mut s.attributes))
    }
    pub(crate) fn set_attribute(&mut self, a: Attribute, v: u8) {
        self.devices.byte_time(|s| {
            *a.of(&mut s.attributes) = v;
            v
        });
    }
    /// Stop at invalid IDs or the reserved final byte, even in a malformed save.
    pub(crate) fn keyword(&mut self, index: u32) -> u8 {
        self.devices.byte_time(|s| {
            s.keywords[..KEYWORDS - 1]
                .get(index as usize)
                .copied()
                .filter(|&id| (id as usize) < KEYWORDS - 1)
                .unwrap_or(255)
        })
    }
    pub(crate) fn set_keyword(&mut self, index: u32, v: u8) {
        self.devices.byte_time(|s| {
            if let Some(k) = s.keywords.get_mut(index as usize) {
                *k = v
            }
            v
        });
    }

    pub(crate) fn get(&mut self, variable: impl Variable) -> u16 {
        self.devices.word_time(|s| match variable.of(s) {
            Some(v) => *v,
            None => variable.stray(s),
        })
    }
    pub(crate) fn set(&mut self, variable: impl Variable, v: u16) {
        self.devices.word_time(|s| {
            if let Some(word) = variable.of(s) {
                *word = v
            } else if let Some(word) = variable.stray_target().and_then(|f| f.of(s)) {
                *word = v
            }
            v
        });
    }
    /// One half of a word, at the cost of one access.
    fn half(&mut self, variable: impl Variable, half: usize, write: Option<u8>) -> u8 {
        self.devices.byte_time(|s| {
            let Some(word) = variable.of(s) else {
                return write.unwrap_or(0);
            };
            let mut bytes = word.to_le_bytes();
            if let Some(v) = write {
                bytes[half] = v;
                *word = u16::from_le_bytes(bytes)
            }
            bytes[half]
        })
    }
    pub(crate) fn low(&mut self, variable: impl Variable) -> u8 {
        self.half(variable, 0, None)
    }
    pub(crate) fn high(&mut self, variable: impl Variable) -> u8 {
        self.half(variable, 1, None)
    }
    pub(crate) fn set_low(&mut self, variable: impl Variable, v: u8) {
        self.half(variable, 0, Some(v));
    }
    pub(crate) fn set_high(&mut self, variable: impl Variable, v: u8) {
        self.half(variable, 1, Some(v));
    }
    /// Add to a word and return the sum.
    pub(crate) fn add(&mut self, variable: impl Variable, v: u16) -> u16 {
        let sum = self.get(variable).wrapping_add(v);
        self.set(variable, sum);
        sum
    }
}
