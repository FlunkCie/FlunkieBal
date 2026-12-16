//! A room: its seats, its lobby and the match, which runs here and nowhere else.

use crate::{debug, info, warn};
use flunkiebal_core::game::{Ev, Foot, Game, Mode, State, ThrowSpec};
use flunkiebal_core::proto::*;
use glam::Vec3;
use std::collections::VecDeque;
use std::time::Instant;
use tokio::sync::{mpsc, watch};

/// How long the match waits when someone's connection goes, per drop…
pub const PAUSE_ONE: f32 = 15.0;
/// …and in total per person per match, so nobody can hold everyone hostage.
pub const PAUSE_TOTAL: f32 = 40.0;
/// A little breath after someone is back.
const PAUSE_BACK: f32 = 1.5;
/// Nothing heard from a screen for this long (the app is asleep, a dead connection): they're away.
pub const SILENT: f32 = 4.0;
/// A seat stays reserved this long after the connection went.
const SEAT_KEEP_LOBBY: f32 = 20.0;
const SEAT_KEEP_MATCH: f32 = 120.0;
/// An idle thrower gets this long.
pub const AIM_LIMIT: f32 = 30.0;
/// From this round trip on someone's connection is called slow.
const SLOW_RTT: f32 = 0.25;
/// How much late STOP-hearing we forgive, at most.
const MAX_STOP_GRACE: f32 = 0.5;
const DIGESTS: usize = 200;

#[derive(Clone)]
pub struct Conn {
    pub tx: mpsc::UnboundedSender<String>,
    pub snap: watch::Sender<String>,
    pub id: u64,
}

/// How long the result stays up before the room is a lobby again (seconds).
pub const OVER_HOLD: f32 = 8.0;

pub struct Seat {
    pub m: Member,
    /// the account's rating (less `START_RATING`), kept up to date in a matched room's lobby
    pub rating: f32,
    pub token: String,
    pub conn: Option<Conn>,
    pub last_heard: Instant,
    pub gone_at: Option<Instant>,
    pub rtt: f32,
    pub ack: u32,
    pub hold: bool,
    /// a verified friend code: this person's matches count for stats with friends
    account: Option<String>,
    throws: u32,
    hits: u32,
    emoted: Option<Instant>,
    /// when they last passed on where they aim (at most `AIM_RATE` a second)
    aimed: Option<Instant>,
    /// when their last few chat messages were, to slow down a flood
    chats: Vec<Instant>,
    /// was here when the current match started (who joins afterwards waits for the next)
    in_match: bool,
    /// device clock → server clock, for tap times
    tap_off: Option<f64>,
    pause_used: f32,
    /// has been told to everyone as gone
    away_told: bool,
    slow_told: bool,
    desyncs: u32,
    desync_run: u32,
    rejected: u32,
    late_snaps: u32,
    rtt_max: f32,
}

pub struct Pause {
    who: u32,
    left: f32,
    /// they're back, the match goes on after `left`
    back: bool,
}

pub struct Room {
    pub code: String,
    pub host: u32,
    pub open: bool,
    pub arena: String,
    pub diff: u8,
    pub phase: u8,
    pub seats: Vec<Seat>,
    pub empty_since: Option<Instant>,
    /// the match that just ended, for the hub to file
    pub finished: Option<crate::social::Finished>,
    /// when the last match ended: the room goes back to its lobby `OVER_HOLD` later
    over_at: Option<Instant>,
    /// the bet, in coins each (0: none), and what was put in for the match running now:
    /// (friend code, seat, team, coins)
    pub stake: u32,
    pub bets: Vec<(String, u32, u8, u32)>,
    /// what kind of bet is on the table (`BET_*`), and the players who've said yes to it
    pub bet_kind: u8,
    pub agreed: Vec<u32>,
    /// side bets offered in the lobby: (seat, team, coins)
    pub sides: Vec<(u32, u8, u32)>,
    /// side bets taken at kickoff: (friend code, seat, team, coins)
    pub side_bets: Vec<(String, u32, u8, u32)>,
    /// which team hit first in this match
    first_hit: Option<u8>,
    last_thrower: Option<u32>,
    game: Game,
    log: EvLog,
    match_id: u32,
    seq: u32,
    snap_acc: f32,
    now: f32,
    started: Instant,
    pause: Option<Pause>,
    aim_t: f32,
    digests: VecDeque<(u32, u32)>,
    matches_played: u32,
    status_acc: f32,
    roster_dirty: bool,
    /// a tournament in the lobby's settings (0: none, else how many teams), and the one being played
    pub tourney_size: u8,
    /// the host picked Random: a new arena at every kick-off
    pub arena_random: bool,
    pub tourney: Option<Tourney>,
    /// in a tournament: each seat's tournament team (`squad`) and the team it had in the lobby (the match on
    /// puts everyone not in it to watch)
    home: Vec<(u32, u8, u8)>,
    /// matchmaking made this room: its matches start by themselves, at this time
    pub mm: bool,
    pub auto_start: Option<Instant>,
    /// coins the room has decided on (tournament wins), for the hub to pay: (friend code, coins, why)
    pub grants: Vec<(String, u32, String)>,
}

pub fn out(m: &FromServer) -> String {
    serde_json::to_string(m).unwrap_or_default()
}

impl Room {
    pub fn new(code: String, host: u32, seed: u64) -> Room {
        Room { code, host, open: false, arena: "vondel".into(), diff: 1, phase: PHASE_LOBBY, seats: Vec::new(), empty_since: None, finished: None, over_at: None, stake: 0, bets: Vec::new(), bet_kind: BET_TEAM, agreed: Vec::new(), sides: Vec::new(), side_bets: Vec::new(), first_hit: None, last_thrower: None, game: Game::new(seed), log: EvLog::default(), match_id: seed as u32 & 0xffff, seq: 0, snap_acc: 0.0, now: 0.0, started: Instant::now(), pause: None, aim_t: 0.0, digests: VecDeque::new(), matches_played: 0, status_acc: 0.0, roster_dirty: false, tourney_size: 0, arena_random: false, tourney: None, home: Vec::new(), mm: false, auto_start: None, grants: Vec::new() }
    }
    pub fn host_name(&self) -> String {
        self.seats.iter().find(|s| s.m.id == self.host).map_or(String::new(), |s| s.m.name.clone())
    }
    pub fn seat(&mut self, id: u32) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|s| s.m.id == id)
    }
    fn name(&self, id: u32) -> String {
        self.seats.iter().find(|s| s.m.id == id).map_or("Someone".into(), |s| s.m.name.clone())
    }
    pub fn send(&self, id: u32, m: &FromServer) {
        if let Some(c) = self.seats.iter().find(|s| s.m.id == id).and_then(|s| s.conn.as_ref()) {
            let _ = c.tx.send(out(m));
        }
    }
    pub fn all(&self, m: &FromServer) {
        let t = out(m);
        for s in &self.seats {
            if let Some(c) = &s.conn {
                let _ = c.tx.send(t.clone());
            }
        }
    }
    fn others(&self, except: u32, m: &FromServer) {
        let t = out(m);
        for s in self.seats.iter().filter(|s| s.m.id != except) {
            if let Some(c) = &s.conn {
                let _ = c.tx.send(t.clone());
            }
        }
    }
    fn members(&self) -> Vec<Member> {
        self.seats.iter().map(|s| s.m.clone()).collect()
    }
    pub fn roster(&mut self) {
        self.roster_dirty = false;
        let m = FromServer::Roster { members: self.members(), host: self.host, arena: self.arena.clone(), diff: self.diff, phase: self.phase, open: self.open, stake: self.stake, tourney: self.tourney_size, mm: self.mm };
        self.all(&m);
    }
    pub fn send_bets(&self) {
        self.all(&FromServer::Bets { kind: self.bet_kind, stake: self.stake, agreed: self.agreed.clone(), sides: self.sides.clone() });
    }
    /// The players (on a team, not watching) who haven't said yes to the bet yet.
    pub fn not_agreed(&self) -> Vec<String> {
        self.seats.iter().filter(|s| s.m.team < SPECTATOR && !self.agreed.contains(&s.m.id)).map(|s| s.m.name.clone()).collect()
    }
    pub fn agree(&mut self, id: u32, yes: bool) {
        if self.mm || self.phase == PHASE_PLAYING || !self.seats.iter().any(|s| s.m.id == id && s.m.team < SPECTATOR) {
            return;
        }
        self.agreed.retain(|x| *x != id);
        if yes && self.stake > 0 {
            self.agreed.push(id);
        }
        self.send_bets();
    }
    /// A side bet (already checked against their coins by the hub). 0 coins takes it back.
    pub fn side_bet(&mut self, id: u32, team: u8, coins: u32) {
        if self.mm || self.phase == PHASE_PLAYING || team > 1 || !SIDE_STAKES.contains(&coins) {
            return;
        }
        self.sides.retain(|s| s.0 != id);
        if coins > 0 {
            self.sides.push((id, team, coins));
        }
        self.send_bets();
    }
    pub fn notice(&self, title: impl Into<String>, sub: impl Into<String>) {
        self.all(&FromServer::Notice { title: title.into(), sub: sub.into() });
    }

    // ---------- people coming and going ----------
    /// The people who play (not those watching).
    pub fn players(&self) -> usize {
        self.seats.iter().filter(|s| s.m.team < SPECTATOR).count()
    }
    /// Every seat's rating (less `START_RATING`), from its account: for `balance`.
    pub fn set_ratings(&mut self, rating: impl Fn(&str) -> f32) {
        for s in self.seats.iter_mut() {
            s.rating = s.account.as_deref().map_or(0.0, &rating);
        }
    }
    /// Matchmaking's teams: the players split as evenly as can be (sizes, then the two teams' average
    /// ratings), moving as few people as that allows. Watchers stay watching.
    pub fn balance(&mut self) {
        let ps: Vec<(u32, f32, u8)> = self.seats.iter().filter(|s| s.m.team < SPECTATOR).map(|s| (s.m.id, s.rating, s.m.team)).collect();
        let n = ps.len();
        if n < 2 || n > 2 * TEAM_MAX {
            return;
        }
        let mut best: Option<(f32, usize, u32)> = None;
        for mask in 0u32..(1 << n) {
            let a = mask.count_ones() as usize;
            if a != n / 2 && a != n - n / 2 {
                continue;
            }
            let (mut sum, mut moved) = ([0.0f32; 2], 0);
            for (k, p) in ps.iter().enumerate() {
                let t = (mask >> k & 1) as usize;
                sum[t] += p.1;
                moved += (p.2 as usize != t) as usize;
            }
            let diff = (sum[0] / (n - a).max(1) as f32 - sum[1] / a.max(1) as f32).abs();
            // ratings within a point are as good as even: then fewer moves win
            let better = best.map_or(true, |(d, m, _)| diff < d - 1.0 || (diff <= d + 1.0 && moved < m));
            if better {
                best = Some((diff, moved, mask));
            }
        }
        let Some((diff, moved, mask)) = best else { return };
        for (k, p) in ps.iter().enumerate() {
            if let Some(s) = self.seat(p.0) {
                s.m.team = (mask >> k & 1) as u8;
            }
        }
        if moved > 0 {
            info!("room={} teams balanced: {moved} moved, ratings {diff:.0} apart", self.code);
        }
        self.roster_dirty = true;
    }
    #[allow(clippy::too_many_arguments)]
    pub fn add_seat(&mut self, id: u32, name: String, look: [u8; 7], wear: [u8; 8], beer: u8, ball: u8, token: String, conn: Conn, watch: bool) {
        // join the smaller team (or just watch)
        let t = if watch {
            SPECTATOR
        } else if team_of(&self.members(), 1).len() <= team_of(&self.members(), 0).len() && !self.seats.is_empty() {
            1
        } else {
            0
        };
        self.seats.push(Seat { m: Member { id, name, team: t, look, wear, beer, ball, squad: 0, away: false }, token, conn: Some(conn), last_heard: Instant::now(), gone_at: None, rtt: 0.0, ack: 0, hold: false, account: None, throws: 0, hits: 0, emoted: None, aimed: None, chats: Vec::new(), in_match: false, tap_off: None, pause_used: 0.0, away_told: false, slow_told: false, desyncs: 0, desync_run: 0, rejected: 0, late_snaps: 0, rtt_max: 0.0, rating: 0.0 });
        if self.tourney_size > 0 && t < SPECTATOR {
            let count = |sq: u8| self.seats.iter().filter(|s| s.m.team < SPECTATOR && s.m.squad == sq && s.m.id != id).count();
            let free = (0..TOURNEY_SQUADS as u8).find(|q| count(*q) == 0).or_else(|| (0..TOURNEY_SQUADS as u8).find(|q| count(*q) < TEAM_MAX));
            if let Some(s) = self.seat(id) {
                match free {
                    Some(q) => s.m.squad = q,
                    None => s.m.team = SPECTATOR,
                }
            }
        }
        self.empty_since = None;
        self.roster();
    }
    pub fn account_of(&self, id: u32) -> Option<String> {
        self.seats.iter().find(|s| s.m.id == id).and_then(|s| s.account.clone())
    }
    pub fn set_account(&mut self, id: u32, account: Option<String>) {
        if let Some(s) = self.seat(id) {
            s.account = account;
        }
    }
    /// The socket under this seat closed.
    pub fn conn_lost(&mut self, id: u32, conn_id: u64, why: &str) {
        let code = self.code.clone();
        let Some(s) = self.seat(id) else { return };
        if s.conn.as_ref().map_or(true, |c| c.id != conn_id) {
            return; // an old socket: they have already resumed on a new one
        }
        s.conn = None;
        s.gone_at = Some(Instant::now());
        warn!("room={code} player={id} ({}) connection lost: {why}; rtt={:.0}ms", s.m.name, s.rtt * 1000.0);
        self.mark_away(id);
    }
    fn mark_away(&mut self, id: u32) {
        let Some(s) = self.seat(id) else { return };
        if s.away_told {
            return;
        }
        s.away_told = true;
        s.m.away = true;
        s.hold = false;
        let (name, used) = (s.m.name.clone(), s.pause_used);
        // someone watching only drops out of the audience
        if s.m.team >= SPECTATOR {
            self.pick_host();
            self.roster_dirty = true;
            return;
        }
        if self.phase == PHASE_PLAYING {
            self.refresh_sides();
            let budget = (PAUSE_TOTAL - used).min(PAUSE_ONE);
            if budget > 0.5 && self.pause.as_ref().map_or(true, |p| p.back) {
                self.pause = Some(Pause { who: id, left: budget, back: false });
                self.others(id, &FromServer::Notice { title: "Connection lost".into(), sub: format!("Waiting for {name} to come back") });
                info!("room={} match={} paused for {name} (up to {budget:.0}s)", self.code, self.match_id);
            } else {
                self.others(id, &FromServer::Notice { title: format!("{name} lost connection"), sub: self.cover_text(id) });
            }
        } else {
            self.notice(format!("{name} lost connection"), "Their seat is kept for a while");
        }
        self.pick_host();
        self.roster_dirty = true;
    }
    /// Who plays on when this person is gone, in words.
    fn cover_text(&self, id: u32) -> String {
        let Some(s) = self.seats.iter().find(|s| s.m.id == id) else { return String::new() };
        let mates = self.seats.iter().any(|o| o.m.team == s.m.team && !o.m.away);
        if mates { "Their teammates cover for them".into() } else { "The computer takes over their players".into() }
    }
    /// Someone is back, on this new socket.
    pub fn resume(&mut self, id: u32, conn: Conn) {
        let code = self.code.clone();
        let Some(s) = self.seat(id) else { return };
        let gone = s.gone_at.take().map_or(0.0, |t| t.elapsed().as_secs_f32());
        s.conn = Some(conn);
        s.last_heard = Instant::now();
        s.tap_off = None;
        let was_away = s.away_told;
        let name = s.m.name.clone();
        info!("room={code} player={id} ({name}) reconnected after {gone:.1}s");
        if was_away {
            self.back(id);
        }
        self.pick_host();
        self.roster();
    }
    fn back(&mut self, id: u32) {
        let Some(s) = self.seat(id) else { return };
        s.away_told = false;
        s.m.away = false;
        let name = s.m.name.clone();
        if self.phase == PHASE_PLAYING {
            self.refresh_sides();
        }
        self.others(id, &FromServer::Notice { title: format!("{name} is back"), sub: String::new() });
        if let Some(p) = self.pause.as_mut() {
            if p.who == id && !p.back {
                p.back = true;
                p.left = PAUSE_BACK;
            }
        }
        self.roster_dirty = true;
    }
    /// They left for good. Their seat goes; the match goes on without them.
    pub fn remove(&mut self, id: u32, why: &str) {
        let Some(ix) = self.seats.iter().position(|s| s.m.id == id) else { return };
        let s = self.seats.remove(ix);
        self.agreed.retain(|x| *x != id);
        self.sides.retain(|x| x.0 != id);
        info!("room={} player={id} ({}) left: {why}; seen rtt max={:.0}ms desyncs={} rejected={} {}", self.code, s.m.name, s.rtt_max * 1000.0, s.desyncs, s.rejected, if self.phase == PHASE_PLAYING { "during a match" } else { "" });
        if self.pause.as_ref().map_or(false, |p| p.who == id) {
            self.pause = None;
        }
        if self.seats.is_empty() {
            return;
        }
        if self.phase == PHASE_PLAYING {
            self.refresh_sides();
        }
        let sub = if self.phase != PHASE_PLAYING { String::new() } else if self.seats.iter().any(|o| o.m.team == s.m.team && !o.m.away) { "Their teammates cover for them".to_string() } else { "The computer takes over their players".to_string() };
        self.notice(format!("{} left", s.m.name), sub);
        self.pick_host();
        self.roster();
    }
    /// The host only runs the lobby: when they're gone somebody else does.
    fn pick_host(&mut self) {
        let here = self.seats.iter().any(|s| s.m.id == self.host && !s.m.away);
        if !here {
            if let Some(n) = self.seats.iter().find(|s| !s.m.away).map(|s| s.m.id) {
                info!("room={} host is now player={n}", self.code);
                self.host = n;
                self.roster_dirty = true;
            }
        }
    }
    fn refresh_sides(&mut self) {
        let ms = self.members();
        set_sides(&mut self.game, &ms, None);
        // players can change hands: each drinks on only while whoever works them now holds DRINK
        for t in 0..2 {
            for i in 0..3 {
                let hold = owner_of(&ms, t, i).and_then(|m| self.seats.iter().find(|s| s.m.id == m.id)).map_or(false, |s| s.hold);
                if !hold {
                    let mut who = [false; 3];
                    who[i] = true;
                    self.game.drink_release(t, who);
                }
            }
        }
        self.game.sides_changed();
    }

    // ---------- lobby ----------
    pub fn set_team(&mut self, id: u32, t: u8) {
        if self.mm {
            self.send(id, &FromServer::Err { msg: "Matchmaking picks the teams".into(), fatal: false });
            return;
        }
        if self.phase == PHASE_PLAYING {
            self.send(id, &FromServer::Err { msg: "You can't switch teams during a match".into(), fatal: false });
            return;
        }
        let t = t.min(SPECTATOR);
        let full = t < SPECTATOR && self.seats.iter().filter(|s| s.m.team == t && s.m.id != id).count() >= TEAM_MAX;
        if full {
            self.send(id, &FromServer::Err { msg: "That team is full: three a side".into(), fatal: false });
            return;
        }
        if let Some(s) = self.seat(id) {
            s.m.team = t;
        }
        // on another side, the bet means something else to them: they say yes again
        self.agreed.retain(|x| *x != id);
        self.roster();
        self.send_bets();
    }
    pub fn config(&mut self, id: u32, arena: String, diff: u8, stake: u32, bet: u8, tourney: u8) {
        if self.mm || id != self.host || self.phase == PHASE_PLAYING || self.tourney.is_some() {
            return;
        }
        let was = self.tourney_size;
        self.tourney_size = if TOURNEY_SIZES.contains(&tourney) { tourney } else { 0 };
        if was == 0 && self.tourney_size > 0 {
            // the two teams so far become the first two tournament teams
            for s in self.seats.iter_mut().filter(|s| s.m.team < SPECTATOR) {
                s.m.squad = s.m.team;
            }
        }
        // a tournament has its own rewards: no bet on it
        let stake = if self.tourney_size > 0 { 0 } else { stake };
        if arena == "random" {
            self.arena_random = true;
        } else if ARENAS.contains(&arena.as_str()) {
            self.arena_random = false;
            self.arena = arena;
        }
        let bet = bet.min(BET_FIRST);
        if STAKES.contains(&stake) && (stake != self.stake || bet != self.bet_kind) {
            // a different bet: everyone says yes to it again
            self.stake = stake;
            self.bet_kind = bet;
            self.agreed.clear();
            self.send_bets();
        }
        self.diff = diff.min(2);
        self.roster();
    }
    /// Who bets in the next match, if it has a bet: (friend code, seat, team, name). Everyone must
    /// have an account, each one only once, with people on both teams.
    pub fn bettors(&self) -> Result<Vec<(String, u32, u8, String)>, String> {
        let mut out: Vec<(String, u32, u8, String)> = Vec::new();
        for s in self.seats.iter().filter(|s| s.m.team < SPECTATOR) {
            let Some(a) = s.account.clone() else { return Err(format!("{} isn't logged in, so can't bet", s.m.name)) };
            if out.iter().any(|o| o.0 == a) {
                return Err(format!("{} is in here twice", s.m.name));
            }
            out.push((a, s.m.id, s.m.team, s.m.name.clone()));
        }
        if !(out.iter().any(|o| o.2 == 0) && out.iter().any(|o| o.2 == 1)) {
            return Err("A bet needs people on both teams".into());
        }
        Ok(out)
    }
    pub fn start(&mut self, id: u32) {
        if id != self.host {
            self.send(id, &FromServer::Err { msg: "Only the host can start the match".into(), fatal: false });
            return;
        }
        if self.phase == PHASE_PLAYING {
            return;
        }
        if self.tourney_size > 0 && self.tourney.is_none() {
            return self.tourney_begin();
        }
        self.begin_match();
    }
    // ---------- tournaments ----------
    /// The host starts a tournament: the room's two teams (those with people in them) and the computer's
    /// teams round them, in a bracket; the first match the people play is next.
    fn tourney_begin(&mut self) {
        // every tournament team with people in it is an entrant, named after them (as many as fit)
        let mut humans: Vec<String> = Vec::new();
        let mut map: Vec<Option<u8>> = vec![None; TOURNEY_SQUADS];
        for (sq, slot) in map.iter_mut().enumerate() {
            let v: Vec<String> = self.seats.iter().filter(|s| s.m.team < SPECTATOR && s.m.squad as usize == sq).map(|s| s.m.name.clone()).collect();
            if !v.is_empty() && humans.len() < self.tourney_size as usize {
                *slot = Some(humans.len() as u8);
                humans.push(if v.len() > 1 { format!("{} & co", v[0]) } else { v[0].clone() });
            }
        }
        if humans.is_empty() {
            return;
        }
        let seed = (self.game.rng.f() * 1e9) as u64 ^ self.match_id as u64;
        let mut t = Tourney::new(self.tourney_size, &humans, seed);
        t.humans = map;
        self.home = self.seats.iter().map(|s| (s.m.id, if s.m.team < SPECTATOR { s.m.squad } else { u8::MAX }, s.m.team)).collect();
        info!("room={} tournament of {} begins: {}", self.code, t.size, t.names.join(", "));
        self.tourney = Some(t);
        self.tourney_next();
    }
    /// Join a tournament team in the lobby (three people at most each).
    pub fn set_squad(&mut self, id: u32, sq: u8) {
        if self.mm || self.phase == PHASE_PLAYING || self.tourney_size == 0 || self.tourney.is_some() || sq as usize >= TOURNEY_SQUADS {
            return;
        }
        if self.seats.iter().filter(|s| s.m.team < SPECTATOR && s.m.squad == sq && s.m.id != id).count() >= TEAM_MAX {
            self.send(id, &FromServer::Err { msg: "That team is full: three each".into(), fatal: false });
            return;
        }
        let playing = self.players();
        let me_playing = self.seats.iter().any(|s| s.m.id == id && s.m.team < SPECTATOR);
        if !me_playing && playing >= TOURNEY_PEOPLE {
            self.send(id, &FromServer::Err { msg: "The tournament is full".into(), fatal: false });
            return;
        }
        if let Some(s) = self.seat(id) {
            s.m.squad = sq;
            if s.m.team >= SPECTATOR {
                s.m.team = 0;
            }
        }
        self.roster();
    }
    /// The most people who can play in this room.
    pub fn max_people(&self) -> usize {
        if self.tourney_size > 0 { TOURNEY_PEOPLE } else { MAX_PEOPLE }
    }
    /// On to the next match the people play; the computer's matches before it are decided by the dice. When
    /// none of the people is left, the rest is decided too, and the room is a lobby again.
    fn tourney_next(&mut self) {
        let Some(mut t) = self.tourney.take() else { return };
        loop {
            if t.champion.is_some() {
                break;
            }
            let pending = t.pending();
            if let Some(&(a, b)) = pending.iter().find(|(a, b)| t.human(*a) || t.human(*b)) {
                // the computer's matches of this round first, then this one
                let cpu: Vec<(u8, u8)> = pending.iter().copied().filter(|(x, y)| !t.human(*x) && !t.human(*y)).collect();
                for (x, y) in cpu {
                    let w = if self.game.rng.f() < 0.5 { x } else { y };
                    t.record(x, y, w);
                }
                t.playing = Some((a, b));
                break;
            }
            let Some(&(x, y)) = pending.first() else { break };
            let w = if self.game.rng.f() < 0.5 { x } else { y };
            t.record(x, y, w);
        }
        let done = t.champion.is_some();
        if let (Some(c), true) = (t.champion, done) {
            info!("room={} tournament won by {}", self.code, t.names[c as usize]);
            if t.human(c) {
                let pay = skill_pay(tourney_champion_pay(t.size) * 2, self.diff);
                self.grant_entrant(&t, c, pay, "Tournament champions!");
            }
        }
        if done {
            self.all(&FromServer::Tourney { tourney: t });
            self.tourney_end();
            return;
        }
        let (a, b) = t.playing.unwrap_or((0, 1));
        // a fresh arena for every match
        let pick = (self.game.rng.f() * ARENAS.len() as f32) as usize % ARENAS.len();
        self.arena = ARENAS[pick].to_string();
        t.arena = self.arena.clone();
        // who plays: the entrant on each side; everyone else (other teams, those out, latecomers) watches
        let home = self.home.clone();
        for s in self.seats.iter_mut() {
            let sq = home.iter().find(|x| x.0 == s.m.id).map_or(u8::MAX, |x| x.1);
            let e = t.humans.get(sq as usize).copied().flatten();
            s.m.team = match e {
                Some(e) if e == a => 0,
                Some(e) if e == b => 1,
                _ => SPECTATOR,
            };
        }
        let sub = format!("{} vs {}", t.names[a as usize], t.names[b as usize]);
        let title = t.round_name();
        self.all(&FromServer::Tourney { tourney: t.clone() });
        self.tourney = Some(t);
        // (the roster goes out with the match: straight from one match to the next, no lobby between)
        self.begin_match();
        self.notice(title, sub);
    }
    /// The tournament's done: everyone back on the team they picked, and the lobby.
    fn tourney_end(&mut self) {
        let home = std::mem::take(&mut self.home);
        for s in self.seats.iter_mut() {
            if let Some(h) = home.iter().find(|x| x.0 == s.m.id) {
                s.m.team = h.2;
            }
        }
        self.tourney = None;
        self.phase = PHASE_LOBBY;
        self.roster_dirty = true;
    }
    /// Coins to everyone (with an account) who plays for entrant `e`.
    fn grant_entrant(&mut self, t: &Tourney, e: u8, n: u32, why: &str) {
        let Some(sq) = t.humans.iter().position(|h| *h == Some(e)) else { return };
        for s in &self.seats {
            let home = self.home.iter().find(|x| x.0 == s.m.id).map(|x| x.1);
            if home == Some(sq as u8) {
                if let Some(a) = s.account.clone() {
                    self.grants.push((a, n, why.to_string()));
                }
            }
        }
    }
    /// A tournament match is over: the bracket moves on, and its winners are paid.
    fn tourney_result(&mut self, w: usize) {
        let Some(mut t) = self.tourney.take() else { return };
        if let Some((a, b)) = t.playing {
            let winner = if w == 0 { a } else { b };
            t.record(a, b, winner);
            if t.human(winner) {
                self.grant_entrant(&t, winner, skill_pay(TOURNEY_WIN_PAY * 2, self.diff), &format!("Won the {}", t.round_name().to_lowercase()));
            }
            self.all(&FromServer::Tourney { tourney: t.clone() });
        }
        self.tourney = Some(t);
    }
    fn begin_match(&mut self) {
        if self.phase == PHASE_PLAYING {
            return;
        }
        if self.arena_random && self.tourney.is_none() {
            let pick = (self.game.rng.f() * ARENAS.len() as f32) as usize % ARENAS.len();
            self.arena = ARENAS[pick].to_string();
        }
        self.match_id = self.match_id.wrapping_add(1);
        self.seq = 0;
        self.log = EvLog::default();
        self.digests.clear();
        self.pause = None;
        self.aim_t = 0.0;
        self.phase = PHASE_PLAYING;
        self.started = Instant::now();
        self.matches_played += 1;
        self.bets.clear();
        self.side_bets.clear();
        self.first_hit = None;
        for s in self.seats.iter_mut() {
            s.pause_used = 0.0;
            s.hold = false;
            s.in_match = s.m.team < SPECTATOR;
            s.throws = 0;
            s.hits = 0;
            s.desyncs = 0;
            s.desync_run = 0;
            s.rejected = 0;
        }
        let g = &mut self.game;
        g.bounds = arena_bounds(&self.arena);
        g.grav = flunkiebal_core::proto::arena_gravity(&self.arena);
        g.start_match(Mode::Online, self.diff as usize);
        let ms = self.members();
        set_sides(&mut self.game, &ms, None);
        self.game.restart_online();
        // the kick-off: everyone's screen tours the pitch and shows the match-up first
        self.game.kickoff = flunkiebal_core::game::KICKOFF;
        self.game.net_ev.clear();
        self.game.sfx.clear();
        self.game.stat_ev.clear();
        let team = |t: u8| self.seats.iter().filter(|s| s.m.team == t).map(|s| s.m.name.clone()).collect::<Vec<_>>().join(",");
        info!("room={} match={} started arena={} diff={} teamA=[{}] teamB=[{}]", self.code, self.match_id, self.arena, self.diff, team(0), team(1));
        self.roster();
        self.snap_acc = 1.0; // the first snapshot goes out right away
    }

    // ---------- in the match ----------
    pub fn qm(&self, id: u32, i: u8) {
        if (i as usize) < 9 {
            self.others(id, &FromServer::Qm { i, from: id });
        }
    }
    /// A typed message, passed on to everyone else; at most 5 in 5 s, and not two within 0.4 s.
    pub fn chat(&mut self, id: u32, text: String) {
        let text = flunkiebal_core::proto::clean_chat(&text);
        if text.is_empty() {
            return;
        }
        let code = self.code.clone();
        let Some(s) = self.seat(id) else { return };
        s.chats.retain(|t| t.elapsed().as_secs_f32() < 5.0);
        if s.chats.len() >= 5 || s.chats.last().map_or(false, |t| t.elapsed().as_secs_f32() < 0.4) {
            return;
        }
        s.chats.push(Instant::now());
        debug!("room={} chat from={} ({}): {}", code, id, s.m.name, text);
        self.others(id, &FromServer::Chat { text, from: id });
    }
    /// Just passed on: emotes live on the screens and change nothing in the match.
    pub fn emote(&mut self, id: u32, i: u8) {
        if i as usize >= flunkiebal_core::anim::EMOTES.len() {
            return;
        }
        let Some(s) = self.seat(id) else { return };
        if s.emoted.map_or(false, |t| t.elapsed().as_secs_f32() < 0.5) {
            return;
        }
        s.emoted = Some(Instant::now());
        self.others(id, &FromServer::Emote { i, from: id });
    }
    /// Where the thrower has the ball, passed on: only theirs, while they aim, near them, and not too often.
    pub fn aim(&mut self, id: u32, p: [f32; 3]) {
        const AIM_RATE: f32 = 25.0;
        let g = &self.game;
        if g.state != State::Aim || !p.iter().all(|x| x.is_finite()) {
            return;
        }
        let (t, i) = (g.turn, g.teams[g.turn].idx);
        let near = Vec3::from_array(p).distance(g.teams[t].players[i].pos) < 2.5;
        if !near || owner_of(&self.members(), t, i).map(|m| m.id) != Some(id) {
            return;
        }
        let Some(s) = self.seat(id) else { return };
        if s.aimed.is_some_and(|at| at.elapsed().as_secs_f32() < 1.0 / AIM_RATE) {
            return;
        }
        s.aimed = Some(Instant::now());
        self.others(id, &FromServer::Aim { p, from: id });
    }
    /// A device's tap time on the server's clock (in ms).
    fn tap_time(&mut self, id: u32, at: f64) -> Option<f64> {
        let now = self.started.elapsed().as_secs_f64() * 1000.0;
        let s = self.seat(id)?;
        // the smallest difference seen is the one with the least network in it
        let off = s.tap_off.map_or(now - at, |o: f64| o.min(now - at));
        s.tap_off = Some(off);
        Some((at + off).min(now))
    }
    pub fn input(&mut self, id: u32, n: u32, i: Input) {
        let Some(seat) = self.seat(id) else { return };
        if n <= seat.ack {
            return; // old news after a reconnect
        }
        seat.ack = n;
        let team = seat.m.team as usize;
        // someone watching plays no one
        if self.phase != PHASE_PLAYING || team >= SPECTATOR as usize {
            return;
        }
        // everyone works their own players: their own beer, their own runner
        let who = owned(&self.members(), team, id);
        let paused = self.pause.is_some();
        match i {
            Input::Throw { o, yaw, dist, curve, ring } => {
                let g = &self.game;
                let t = g.turn;
                let idx = g.teams[t].idx;
                let owner = owner_of(&self.members(), t, idx).map(|m| m.id);
                let why = if g.state != State::Aim {
                    Some("It's not time to throw")
                } else if owner != Some(id) {
                    Some("It's someone else's throw")
                } else if paused {
                    Some("The match is paused")
                } else if ![o[0], o[1], o[2], yaw, dist, curve].iter().all(|x| x.is_finite()) || Vec3::from_array(o).distance(g.teams[t].players[idx].pos) > 4.0 {
                    warn!("room={} player={id} sent an impossible throw {o:?}", self.code);
                    Some("That throw didn't look right")
                } else {
                    None
                };
                if let Some(w) = why {
                    self.reject(id, n, w);
                    return;
                }
                debug!("room={} player={id} throws dist={dist:.1} ring={ring}", self.code);
                if let Some(s) = self.seat(id) {
                    s.throws += 1;
                }
                self.last_thrower = Some(id);
                self.game.launch(t, ThrowSpec { origin: Vec3::from_array(o), yaw, dist: dist.clamp(1.2, 13.0), curve: curve.clamp(-1.0, 1.0), ring: ring.min(3) });
                self.aim_t = 0.0;
            }
            Input::Drink { hold, at } => {
                if let Some(s) = self.seat(id) {
                    s.hold = hold;
                }
                if hold {
                    if paused {
                        return;
                    }
                    self.game.tap_ms = self.tap_time(id, at);
                    self.game.drink_press(team, who);
                    self.game.tap_ms = None;
                } else {
                    self.game.drink_release(team, who);
                }
            }
            Input::Pad { foot, at } => {
                if paused {
                    return;
                }
                self.game.tap_ms = self.tap_time(id, at);
                self.game.pad_press(team, who, if foot == 0 { Foot::L } else { Foot::R });
                self.game.tap_ms = None;
            }
            Input::Sneak => {
                if !paused {
                    self.game.start_sneak_for(team, who);
                }
            }
        }
    }
    fn reject(&mut self, id: u32, n: u32, why: &str) {
        let code = self.code.clone();
        if let Some(s) = self.seat(id) {
            s.rejected += 1;
            warn!("room={code} player={id} ({}) input {n} rejected: {why}; rtt={:.0}ms", s.m.name, s.rtt * 1000.0);
        }
        self.send(id, &FromServer::Reject { n, why: why.into() });
    }
    /// A heartbeat. Also where a screen's view of the match is checked against the real one.
    pub fn heartbeat(&mut self, id: u32, r: f32, s_no: u32, d: u32) {
        let expected = self.digests.iter().find(|(q, _)| *q == s_no).map(|x| x.1);
        let (code, match_id, seq, playing) = (self.code.clone(), self.match_id, self.seq, self.phase == PHASE_PLAYING);
        let Some(s) = self.seat(id) else { return };
        s.last_heard = Instant::now();
        if r > 0.0 {
            s.rtt = if s.rtt == 0.0 { r } else { s.rtt * 0.7 + r * 0.3 };
            s.rtt_max = s.rtt_max.max(r);
        }
        let slow = s.rtt > SLOW_RTT;
        if slow && !s.slow_told {
            s.slow_told = true;
            warn!("room={code} player={id} ({}) slow connection: rtt={:.0}ms", s.m.name, s.rtt * 1000.0);
        } else if s.slow_told && s.rtt < SLOW_RTT * 0.7 {
            s.slow_told = false;
            info!("room={code} player={id} ({}) connection recovered: rtt={:.0}ms", s.m.name, s.rtt * 1000.0);
        }
        // the screen is falling behind: it reported a snapshot long gone
        if playing && s_no != 0 && seq.saturating_sub(s_no) > 3 * SNAP_HZ as u32 {
            s.late_snaps += 1;
            if s.late_snaps % 5 == 1 {
                warn!("room={code} match={match_id} player={id} ({}) is {} snapshots behind", s.m.name, seq - s_no);
            }
        }
        if let Some(e) = expected {
            if e != d {
                s.desyncs += 1;
                s.desync_run += 1;
                warn!("room={code} match={match_id} player={id} ({}) DESYNC at snapshot {s_no}: screen {d:08x} server {e:08x} ({} in a row, {} total)", s.m.name, s.desync_run, s.desyncs);
                if s.desync_run == 2 {
                    self.send(id, &FromServer::Notice { title: "Out of sync".into(), sub: "Repairing your view of the match…".into() });
                }
            } else {
                if s.desync_run > 0 {
                    info!("room={code} match={match_id} player={id} ({}) back in sync after {} bad checks", s.m.name, s.desync_run);
                }
                s.desync_run = 0;
            }
        }
        // heard from again after going silent
        if self.seats.iter().any(|x| x.m.id == id && x.away_told && x.conn.is_some()) {
            info!("room={code} player={id} woke up again");
            self.back(id);
        }
    }
    pub fn hard_reset_ack(&mut self, id: u32) {
        if let Some(s) = self.seat(id) {
            s.ack = 0;
        }
    }

    /// One step of the room. Returns false when the room is done for.
    pub fn tick(&mut self, dt: f32) -> bool {
        self.watch_seats();
        if self.seats.is_empty() {
            return false;
        }
        if self.seats.iter().all(|s| s.conn.is_none()) {
            let since = *self.empty_since.get_or_insert_with(Instant::now);
            return since.elapsed().as_secs_f32() < 60.0;
        }
        self.empty_since = None;
        self.status_acc += dt;
        if self.status_acc >= 1.0 {
            self.status_acc = 0.0;
            let l = self.seats.iter().map(|s| (s.m.id, (s.rtt * 1000.0).min(9999.0) as u16, if s.m.away { CONN_AWAY } else if s.rtt > SLOW_RTT { CONN_SLOW } else { CONN_GOOD })).collect();
            self.all(&FromServer::Status { l });
            if self.phase == PHASE_PLAYING {
                let g = |t: usize| self.seats.iter().filter(|s| s.m.team as usize == t && !s.m.away).map(|s| s.rtt).fold(0.0f32, f32::max);
                self.game.stop_grace = [g(0).min(MAX_STOP_GRACE), g(1).min(MAX_STOP_GRACE)];
            }
        }
        // a while after the final whistle (the winners cheer, everyone sees the result) the room is a lobby
        // again: teams can change, those who watched can play, the host starts the next one
        if self.phase == PHASE_OVER && self.over_at.map_or(false, |t| t.elapsed().as_secs_f32() > OVER_HOLD) {
            self.over_at = None;
            if self.tourney.is_some() {
                // a tournament goes straight on to its next match (or ends, and it's the lobby)
                self.phase = PHASE_LOBBY;
                self.tourney_next();
            } else {
                self.phase = PHASE_LOBBY;
                info!("room={} back to the lobby", self.code);
                self.roster_dirty = true;
                if self.mm {
                    // a matched room plays on by itself; who doesn't want to can leave
                    self.auto_start = Some(Instant::now() + std::time::Duration::from_secs_f32(MM_START * 3.0));
                    self.notice("Next match soon", format!("Starts by itself in {:.0} s · leave to stop", MM_START * 3.0));
                }
            }
        }
        if self.phase == PHASE_LOBBY && self.auto_start.is_some_and(|t| Instant::now() >= t) {
            self.auto_start = None;
            if self.players() >= 1 {
                // whoever's still here, evened out again by rating
                if self.mm {
                    self.balance();
                }
                let pick = (self.game.rng.f() * ARENAS.len() as f32) as usize % ARENAS.len();
                self.arena = ARENAS[pick].to_string();
                self.roster();
                self.begin_match();
            }
        }
        if self.roster_dirty {
            self.roster();
        }
        // after the final whistle the winners still get to cheer
        if self.phase != PHASE_LOBBY {
            self.tick_match(dt);
        }
        true
    }
    fn watch_seats(&mut self) {
        let keep = if self.phase == PHASE_PLAYING { SEAT_KEEP_MATCH } else { SEAT_KEEP_LOBBY };
        let mut drop_ids = Vec::new();
        let mut silent = Vec::new();
        for s in &self.seats {
            if s.gone_at.map_or(false, |t| t.elapsed().as_secs_f32() > keep) {
                drop_ids.push(s.m.id);
            } else if s.conn.is_some() && !s.away_told && s.last_heard.elapsed().as_secs_f32() > SILENT {
                silent.push(s.m.id);
            }
        }
        for id in drop_ids {
            self.remove(id, "didn't come back in time");
        }
        for id in silent {
            warn!("room={} player={id} ({}) silent for {SILENT}s (app asleep or dead connection)", self.code, self.name(id));
            self.mark_away(id);
        }
    }
    fn tick_match(&mut self, dt: f32) {
        let mut running = true;
        let mut left = -1.0;
        let mut who = 0;
        if let Some(p) = self.pause.as_mut() {
            p.left -= dt;
            left = p.left.max(0.0);
            who = p.who;
            if !p.back {
                let w = p.who;
                if let Some(s) = self.seat(w) {
                    s.pause_used += dt;
                }
            }
            let done = self.pause.as_ref().map_or(false, |p| p.left <= 0.0);
            if done {
                let back = self.pause.take().map_or(true, |p| p.back);
                if !back {
                    let (n, sub) = (self.name(who), self.cover_text(who));
                    warn!("room={} match={} {n} didn't come back in time; playing on", self.code, self.match_id);
                    self.notice(format!("Playing on without {n}"), sub);
                }
            } else {
                running = false;
            }
        }
        if running {
            self.game.tick(dt, Vec3::ZERO, Vec3::ZERO);
            self.now += dt;
            // an idle thrower doesn't hold up the match forever
            if self.game.state == State::Aim && self.game.kickoff <= 0.0 {
                self.aim_t += dt;
                if self.aim_t >= AIM_LIMIT {
                    self.aim_t = 0.0;
                    let t = self.game.turn;
                    let who = owner_of(&self.members(), t, self.game.teams[t].idx).map_or(String::from("Nobody"), |m| m.name.clone());
                    info!("room={} match={} {who} took too long, throwing for them", self.code, self.match_id);
                    self.notice("Too slow!", format!("{who} didn't throw, so the ball was thrown for them"));
                    self.last_thrower = None;
                    self.game.auto_throw();
                }
            } else {
                self.aim_t = 0.0;
            }
            let (now, evs, sfx) = (self.now, std::mem::take(&mut self.game.net_ev), std::mem::take(&mut self.game.sfx));
            for e in evs {
                self.log_event(e);
                self.log.push_ev(e, now);
            }
            for s in sfx {
                self.log.push_sx(s, now);
            }
            self.log.prune(now);
            self.game.banners.clear();
            self.game.stat_ev.clear();
            if self.game.show_over {
                self.game.show_over = false;
            }
        }
        self.snap_acc += dt;
        if self.snap_acc >= 1.0 / SNAP_HZ {
            // keep the remainder: starting from zero would slip to every fourth tick, 15 a second
            self.snap_acc = (self.snap_acc - 1.0 / SNAP_HZ).min(1.0 / SNAP_HZ);
            self.seq += 1;
            let mut s = self.game.snapshot(self.match_id, self.seq, &self.log);
            s.pz = left;
            s.pw = who;
            s.al = if self.game.state == State::Aim { (AIM_LIMIT - self.aim_t).max(0.0) } else { -1.0 };
            self.digests.push_back((self.seq, s.dg));
            if self.digests.len() > DIGESTS {
                self.digests.pop_front();
            }
            let body = serde_json::to_string(&s).unwrap_or_default();
            // the players, and everyone watching (also those who came in during the match)
            for seat in self.seats.iter().filter(|s| s.in_match || s.m.team >= SPECTATOR) {
                if let Some(c) = &seat.conn {
                    // the newest snapshot replaces one not yet sent, so a slow phone skips rather than lags
                    let _ = c.snap.send(format!(r#"{{"t":"snap","a":{},"s":{}}}"#, seat.ack, body));
                }
            }
        }
    }
    fn log_event(&mut self, e: Ev) {
        if let Ev::Hit(t, ..) = e {
            self.first_hit.get_or_insert(t as u8);
            // to who threw it; an automatic throw has nobody to credit
            let who = self.last_thrower.take();
            if let Some(s) = who.and_then(|id| self.seat(id)).filter(|s| s.m.team as usize == t) {
                s.hits += 1;
            }
        }
        match e {
            Ev::Over(w) => {
                self.tourney_result(w);
                self.phase = PHASE_OVER;
                self.over_at = Some(Instant::now());
                self.pause = None;
                self.finished = Some(crate::social::Finished {
                    arena: self.arena.clone(),
                    seconds: self.started.elapsed().as_secs() as u32,
                    winner: w as u8,
                    players: self.seats.iter().filter(|s| s.in_match).filter_map(|s| s.account.clone().map(|c| (c, s.m.team, s.throws, s.hits))).collect(),
                    // who left during the match has lost their bet
                    bets: std::mem::take(&mut self.bets).into_iter().map(|(c, seat, t, n)| (c, t, n, self.seats.iter().any(|s| s.m.id == seat), self.seats.iter().find(|s| s.m.id == seat).map_or(0, |s| s.hits))).collect(),
                    kind: self.bet_kind,
                    first_hit: self.first_hit,
                    diff: self.diff,
                    sides: std::mem::take(&mut self.side_bets).into_iter().map(|(c, seat, t, n)| (c, t, n, self.seats.iter().any(|s| s.m.id == seat))).collect(),
                });
                let g = &self.game;
                let dur = self.started.elapsed().as_secs();
                let rtts: Vec<String> = self.seats.iter().map(|s| format!("{}:{:.0}ms/{:.0}ms", s.m.name, s.rtt * 1000.0, s.rtt_max * 1000.0)).collect();
                let desyncs: u32 = self.seats.iter().map(|s| s.desyncs).sum();
                let used: f32 = self.seats.iter().map(|s| s.pause_used).sum();
                info!(
                    "room={} match={} finished winner={} duration={dur}s hits/throws={}/{} vs {}/{} strafbier={}/{} paused={used:.0}s desyncs={desyncs} rtt(now/max)=[{}]",
                    self.code, self.match_id, g.teams[w].name, g.teams[0].hits, g.teams[0].throws, g.teams[1].hits, g.teams[1].throws, g.teams[0].straf, g.teams[1].straf, rtts.join(" ")
                );
                self.roster_dirty = true;
            }
            Ev::Hit(t, ring, curve) => debug!("room={} {} hit ring={ring} curve={curve}", self.code, self.game.teams[t].name),
            Ev::Straf(t, f) => debug!("room={} strafbier {} {}", self.code, self.game.teams[t].name, f.text()),
            Ev::Out(t, left) => debug!("room={} {} player out, {left} left", self.code, self.game.teams[t].name),
            _ => {}
        }
    }
    pub fn summary(&self) -> String {
        let ph = ["lobby", "playing", "over"][self.phase.min(2) as usize];
        let rtt: Vec<String> = self.seats.iter().map(|s| format!("{}={:.0}ms{}", s.m.name, s.rtt * 1000.0, if s.m.away { "(away)" } else { "" })).collect();
        format!("room={} {ph} matches={} state={:?} [{}]", self.code, self.matches_played, self.game.state, rtt.join(" "))
    }
    pub fn seat_by_token(&self, token: &str) -> Option<u32> {
        self.seats.iter().find(|s| s.token == token).map(|s| s.m.id)
    }
    #[cfg(test)]
    pub fn game(&mut self) -> &mut Game {
        &mut self.game
    }
    #[cfg(test)]
    pub fn paused(&self) -> bool {
        self.pause.is_some()
    }
}
