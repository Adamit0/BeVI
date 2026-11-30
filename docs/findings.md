# What was learned on the RX 7900 XTX (2026-11-23 to 2026-11-25)

One PC: i9-12900K (8 fast cores, 8 slow ones, 24 threads), 64 GB, Radeon RX 7900 XTX
24 GB, Windows 11, 1440p, Series X profile. Figures are of diagnostics builds with a
screenshot a second. Scenes are not the same from run to run, so read differences
under about 5 % as nothing. What a switch does is in the comment where it is read.

## Where a frame goes

Median of whole runs, same part of the prologue: 280 ms, then 124, 103, 75, now 46-65.
On the water (first boat mission) 46-53 ms.

The title needs 33 ms. Of a 55 ms frame on the water:

- **The thread that prepares submissions: 48 ms.** It is the wall. Steps of the lists
  18 (refreshes of host copies 10), steps done on the card 7, waiting for descriptor
  records 6, asking the write watch 5, copies in the card's memory 4, the title's bytes
  under shader writes 4.
- **The card: about 41 ms busy**, the next wall.
- **List calls: 36,000 a frame, 230 ms of work** spread over eight threads. In a street
  chase 67,000 calls and 430 ms.
- Descriptor records copied as plain bytes: 400,000 slots looked at, 40,000 mirrored a
  frame, most of them empty.
- Landing what shaders wrote: 16 MB a frame put as dwords, on a thread of its own.

## The one idea behind most of it

On the console the CPU and the graphics processor share memory. Here they do not, so
everything one writes and the other reads must be noticed and moved. Every large cost
is one of four: **noticing** writes of the title (write watch, guards), **noticing**
writes of shaders (hashes on the card, compares on the CPU), **moving** them, and
**waiting** until an order is safe. Gains came from making each of them narrower
(dwords, not pages), wider (threads, AVX2) or later (on the card, behind the frame),
in that order of size:

| What | Frame before | after |
|---|---|---|
| Descriptor records of draws' tables left to the draws | 280 ms | about 124 |
| Our hash passes over card copies, 64 threads a piece | card 79 ms | 66 |
| Preparing on a thread of its own, refreshes and records spread | 103 | 75 |
| List calls written down and translated by eight threads (`VICTORY_THIN`) | 75 | 68 |
| Submissions joined, card steps, textures sent ahead | 68 | about 63 |
| Title bytes under shader writes compared with AVX2 on six threads | 14 ms of it | 4-7 |
| Stores into guarded memory looked at first, fewer guards reset | 69 ms of threads' time | about 6 |

(Each figure is from the run in which it was measured; they overlap and do not add up.)

## Faults found, and what they were

- **Boats sank, the sea plane went under.** The ocean's height and displacement maps are
  textures that compute passes write and the title's physics sample on the CPU. They were
  never brought back to title memory. Fixed by Geckomacabre's read-back as merged in
  fxceless/victory-fork f5c03f3b; on by default here (`VICTORY_TEXTURE_BACK=0`: off).
  With it the boat stays up through a whole run; without it sank in every one.
- **A device loss about every 16 minutes**: a page fault inside a texture made in the same
  tenth of a second. A slot showed it before its upload had run.
  `VICTORY_SHOW_AFTER=1`; none in the sessions since (likely fixed, not proven).
- **A rare lost write** (6 of 200 runs of a stress test): a view was mapped between our
  look at its guards and our lock, and views were opened one after another. None in 603
  runs after.
- **Blocky patches**: indirect dispatches cut at 65,535 groups.
- **Square holes and dashed edges in shadows**: pixel shaders that read their quad's
  neighbours with wave reads; on AMD helper lanes take no part in them.
- **Cube reflections too blurred, wrong materials**: DXIL's `Log` is base 2, and
  normalized buffer codes were one step off.
- **See-through surfaces' mip chain dropped on GeForce cards** (`2da4beb386509b77`, the
  last 64-lane program of the first mission without a host pipeline, 2026-11-28): the
  console builds its sampler after an `s_cbranch_execz` and samples after the join with
  every lane. Per lane the lanes that skip came by the other edge, so the sampler was
  "neither loaded nor built" and every 32-lane form was refused; the driver then refused
  the 64-lane one. The console's scalars go with the wave, which skips only when no lane
  is left: the body's sampler is the one read. It now translates for 32-lane waves.
- **Eyes and glasses glowing in cutscenes** (2026-11-28). Not the tile classifier
  `2cc4c197ee29e291` that bisection first pointed at: it heads a chain of ray-traced
  reflections (ray generation `7168dd781ca7efb9`, an octant histogram `03e3e26783a5799b`,
  a sort, then four programs that walk the ray-tracing structure with
  `image_bvh_intersect_ray`). The structure builder is off unless
  `VICTORY_BVH_BUILDER=1`, so those rays walked memory nothing built, missed, and brought
  back the sky; smooth surfaces glowed. Dropping any link of the chain fixed the eyes.
  Now every program that walks a structure is dropped while the builder is off
  (`walks_unbuilt`, pipeline.rs); the frame keeps its screen-space and probe reflections.
- **Dark interiors without rays** (2026-11-28, runs av142base, av143rt, av144amb). With
  the structure builder (`VICTORY_BVH_BUILDER=1`) the office of the first cutscenes is
  evenly lit, walls and faces, but the run made 3.5 fps against 8.3 and reached 30.7 GB.
  Without it the stand-in at 0.8 left only the sun's patches; everything else was near
  black. The estimate is one bounce of what is on screen; a room's light bounces several
  times (a factor of about 1/(1-albedo), some 2x) and comes through windows that are off
  screen. At 2.5 walls and faces come back, outdoors is not washed out (the boat scene
  gains light on faces in shade), and the frame time is the same. Still short of rays:
  tints follow the brightest thing on screen (orange in the office), a backlit face stays
  dark, and the night party stays nearly black. play.ps1 now sets 2.5.
- **Every ray missed**: the dispatch flag that says counts are threads, not groups.

## Measured and not worth it

- Unordered early pipelines for everything (AMD's compiler crashed).
- Series S profile, smaller textures, a second drawing queue, `ASYNC_SUBMIT` off.
- Mapping pages on sixteen threads: no more pages mapped, frames longer.
- Scalar buffer loads four dwords a call (`VICTORY_SHADER_OPT=127`): no gain on this card.
- Wave sizes, fused multiply-adds, fast reciprocals, raw picked buffers, leaving out
  barriers: nothing to 0.1 ms each. Exact RDNA float rules (`VICTORY_RDNA_FLOAT`): 0.8 ms.
- Running the console's shader code natively on the card: the Windows driver takes no raw
  code, the two generations differ, and a Vulkan host layer ends at the same compiler. What
  is left to gain from shader code was guessed at under 1 ms.
- An on-screen panel of numbers (`VICTORY_PANEL`): it helps finding where a frame goes but
  costs some, so it is off and F3 shows it.
- Joining a submission's parts on several threads (`VICTORY_JOIN_PARTS`, 3 or 8): frames
  3-6 ms shorter in the median, but two to three times as long in frames of 150 ms and more
  (11.4 s against 4.1 s in one run). The title's page-mapping copies then wait on the
  address space's lock behind our page protections.
- The title's page-mapping copies on a thread of ours (`VICTORY_MAP_LATER=1`): more long
  frames. Making hash buffers without waiting for them to be resident, and syncing the
  descriptor heap earlier: nothing.
- Bounding the look for textures to let go to 4 ms and going on next time: no fewer long
  frames; its longest look stayed at 33 ms.
- Where long frames go (timelines of the world at 720p): the title's streaming requests
  about 21 ms each, one copy's refresh 18, the texture look 13 (once 238 ms, while its
  bookkeeping was paged out), page protections 8, threads woken but not yet running 13-15.
  A/B phase lines now give the three longest frames and the time in frames of 150 ms and
  more, since the median hides these.
- Found and fixed: the read cache's file was read by the 20 streaming workers through one
  synchronous handle, and the system lets one read through such a handle at a time. A read
  took 2.7 ms in the median (13.6 at the 99th hundredth) while the title streamed; with a
  handle for each worker 0.28 ms (3.8), and 14-23% less time in frames of 150 ms and more
  in two A/B runs. The source files had such handles already.
- Not the cause of long frames: paging. Phases with many seconds of long frames had no pages
  read back at all, others with 40,000 a second had none.
- Fewer streaming requests at once (6 of 20): the title then waits for its reads, much worse.
- Streaming workers below normal priority (`VICTORY_DSTORAGE_LOW`, on): the title's threads,
  pinned to 14 of 20 processors, waited 23 ms a long frame to run once woken. 12% less time
  in long frames, 6% shorter frames over two A/B runs; within the noise, see below. (The
  world's first A/B phase is always the "off" one and holds the arrival's stall: leave it
  out when comparing.)
- How noisy one A/B run is: with a switch that does nothing, its two halves gave frames of
  85.6 and 76.0 ms and 12.5 and 6.5 s in long frames. Smaller differences prove nothing;
  the durations of the spans and the parts of the preparing line say more.
- Card copies of title buffers from 1 MiB instead of 64 KiB: frames of 130-139 ms, the
  submitting thread waiting 57 ms for the card, which read the buffers over the bus.

- Pooled card hashes (`VICTORY_POOLED_HASHES`, on): the hashes of a copy in the card's memory
  were a committed buffer each, 64 KiB of the card's memory at the least for some hundred bytes,
  made resident on the submitting thread. Some 3,100 were alive late in run av127 (about 190 MB);
  now they are pieces of 4 MiB buffers (one held them all). The submitting thread's time for
  copies in the card's memory did not move (8.1 against 8.3 ms, 9.6 against 9.6).
- Opening a faulted guard with the guards' lock let go (runs av124, av125): the waits for the lock
  halved in one run and doubled in the other, the fault handler's hold grew in both. The change of
  protection is not what holds the lock there. Not kept.

- Why textures and models come late (RTX 5070 Ti laptop, 9-10 fps, runs av135-av139 with
  `VICTORY_DSTORAGE_LOG`, 2026-11-28). A streaming request is read and inflated in 0 ms
  in the median (3 at the 90th hundredth, 30 at the 99th). The time goes around it:
  waiting for a worker, 7 ms in the median but 100-120 at the 90th and 400 at the 99th,
  in bursts of 20,000-40,000 requests in 10 s with all 20 workers busy and hundreds
  waiting; and the title's own steps, which go once a frame: from enqueued to submitted
  (60-85 ms at the 90th) and from the status written to the title seeing it (100-135 at
  the 90th, 500-800 at the 99th). A model or texture that comes in several steps (small
  levels first) pays these per step, about four frames each. In the world a worker
  inflates zlib at 9-17 ms a megabyte against 2-4 before it: the rest of the process
  holds the processors. Not worth it: workers at normal priority (the waits the same,
  frames 10% longer) and the title's idle threads lifted to below normal
  (`VICTORY_TITLE_PRIORITIES` unset): one run had no status seen over 1 s late, the
  next had 12, as runs with them kept idle (10, 19). Shorter frames are what brings
  them sooner.

- Textures sent ahead (`VICTORY_UPLOAD_AHEAD=1`) on the RTX laptop again (run av141ab,
  20 s A/B phases, `VICTORY_POP_WATCH` over the world, 2026-11-28): blocks that blink for a
  frame 0.21 a frame against 0.48, blocks that pop on a still picture 0.25 against 0.44,
  frames the same (89 against 84 ms over the world's phases, within the noise). The
  pictures it saved show nothing broken, and "a texture picked by index changed after its
  upload" came 14 times in a run against 33-111. What broke the picture on 2026-11-26 is
  gone with the fixes since; `-Nvidia` sends textures ahead now.

- Pages the title maps again where they are already shown (`VICTORY_MAP_SAME`, run
  av146same, 2026-11-28): 56 of 202,868 mapped pages were already in place, so skipping
  them saves nothing. The title remaps different pages each time. Code removed.
- Two frames in flight at 1080p (`VICTORY_AB=10,VICTORY_SUBMIT_FRAMES`, run av149sf,
  2026-11-28). It was rejected at 720p, where the submitting thread was busy all the
  time. At 1080p it is idle about a third of the frame. Over the world's phases the
  mean was 81.6 against 88.6 ms, the median of medians 74.8 against 68.6, and long
  frames 15.1 against 17.1 s. That is within the noise of one run, so it is not taken.
- Where the card's time goes at 1080p (`VICTORY_GPU_TIMING=1` with
  `VICTORY_D3D12_DRED=1`, run av148gt). The timed commands add up to 28-54 ms a frame,
  spread over 1,250-1,400 kinds: indirect draws 15-30 ms in 3,000-5,000 commands,
  dispatches 11-17 ms, alias copies 2 ms. The heaviest single program takes 3 ms a frame
  (an indirect mesh draw, 45 a frame). There is no one shader whose translation would pay
  off. In a normal run the card is idle 30-50 ms a frame "behind us", while the
  submitting thread prepares. Its 75 ms of work a frame (av146same, 113 ms frames) is
  steps 38 (refreshes 23 over 6,500 copies, copies in the card's memory 9.5, copies and
  fills 6), the write watch 8, descriptor records 6, the bytes under shader writes 4,
  planning 4 and sending 2.

- Title write faults that open their block without the guards' lock (`VICTORY_FAULT_FREE`,
  runs av150wait-av152ff, 2026-11-28). The holds line now also gives the waits at each
  place the lock is taken. It showed the title's own fault handler waiting 85 times a
  frame, 33 ms of its threads' time, though the lock is held about 8 ms a frame all told.
  The fault made the block writable at once and left a note, and the next holder of the
  lock put its sets right. Those waits went away, but the waits moved to the refreshing
  threads' look at a range (`guard()`). Frames went neither way: better by a few percent
  in the pairs of phases of the first run, worse by 6-13% in those of the second. What
  serializes is `VirtualProtect` itself (one address space, about 1,000 protection
  changes a frame), not our lock. Code removed. Only fewer protection changes would help.

- Side threads of the frame (run av153sw, 2026-11-28). The submitting thread waits about
  7 ms a frame at the end of a submission for the heaps' records, and the title's list
  close waits 5-11 ms for the pass over the heap's views. A round of the heaps' records
  1 ms after a submission instead of 4 (`VICTORY_HEAP_SYNC_EARLY`) did not change that
  wait: removed. The pass now joins its copies' spans on the view threads
  (`VICTORY_SPANS_WIDE`, on): 2.1-3.6 ms a pass where one thread took 3.4-5 ms. The
  close waits did not move visibly, and the frames of that run were all loading.

- The card waits for the heaps' records, not the submitting thread
  (`VICTORY_HEAP_WAIT_CARD`, on; runs av154hw and av155hw, 2026-11-29). A submission sent
  ahead whose round of the heaps' records is not done goes to the queue at once, behind
  `ID3D12CommandQueue::Wait` on a fence that the records' thread signals when its round is
  over (it makes the slots that waited for a texture first). The thread's wait went from
  5-9 ms a frame to under 1. In the steady world phases of av155hw (6 s each, 1,400-1,900
  draws) the four phases with it had medians of 54-57 ms against 60-63 for their
  neighbours without it, and more frames each. A round now serves every submission that
  asked before it began, instead of one round each.

### A longer rest of opened guard blocks (VICTORY_GUARD_REST_LONG, rejected; run av156rest, 2026-11-29)

An opened block of title memory rests 3 ms before it is made read-only again. Resting it 40 ms, about a frame, cut the protection changes in some phases (168 blocks made read-only per frame instead of 250-375, 5.5 ms waiting for the guards instead of 15-16), but not in others (406 vs 375), and the frames were no shorter: medians 66.8 and 65.0 ms against 60-64 for their neighbours in the steady world. A resting block counts as written at each asking, so it is copied again each frame, and that eats what the fewer faults give back. The switch is gone.

### Submissions sent ahead put on the queue by a thread of their own (VICTORY_SEND_THREAD, off; runs av157tl and av158st, 2026-11-29)

A timeline of the world (av157tl, two captures of four frames) had the submitting
thread running 45 ms of a 46 ms frame, while the card ran 19 ms and stood idle 27. The
calls of the submission that need nothing the thread does next now go to a thread of
their own, in the order given (`host/sender.rs`). These are the list that brings copies
in the card's memory up to date, the card's wait for the heaps' records, the
`ExecuteCommandLists` calls and the fence's signal. What the submission takes out of
title memory and the copies' CPU sides is still taken on the submitting thread, in
order. Everything else that uses the drawing queue first waits until that thread has
done what it was given: a submission that is waited for, the fence's other signals, a
fetch on that queue, the tiles' mapping calls, the present.

In the A/B (av158st, 6 s phases) the submitting thread lost what was moved. Copies in
the card's memory went from 8.3 to 6.1 ms a frame and sending the lists from 2.0 to
0.3. The new thread worked 6.6-7.7 ms a frame, and other threads waited 0.2-0.8 ms for
it. The frames did not get shorter: steady world medians were 49.8-56.5 ms with it and
46.8-58.4 without. In both, the submitting thread stood 7-30 ms a frame between its
submissions, waiting for the title's. At 1080p in this scene the wall is before it:

- The title's recording threads. In av157tl, 385 `ExecuteIndirect` calls a frame took
  50 µs or more, 56 ms of list-thread time. 100 other calls took 37 ms.
- Threads waiting for a core: 6 ms of the chain each frame.

It stays off by default, since it costs another 7 ms of a core a frame. It is worth
trying again once the submitting thread is the wall again.

### Inside the recording threads' long list calls; staging buffers made outside the table's lock (VICTORY_STAGING_OUTSIDE, on; runs av159tl, av160tl and av161stg, 2026-11-29)

Spans inside `execute_indirect` and `State::bind` (`draw.rs`; one load of a flag
without the timeline) split the long list calls. In av160tl the timeline's own events
make the frames slower than without it, so the numbers below are for proportions only.
The argument clamp, the batched clamp, finding the arguments and the host's
`ExecuteIndirect` together took under 10 ms a frame, all threads together. Binding took
the rest. Of binding, the descriptor tables (`State::tables`) took 160-360 ms a frame
over all eight recording threads, 3,000-7,000 calls of 30-50 µs each:

- tables made fresh in the list, the first time: 170 ms (5,000 calls);
- the title's own tables, mirrored slot by slot: 110 ms (2,300);
- fresh tables made before in the list: 56 ms (860);
- making views readable (`readable`), inside all three: 200 ms (740).

Most of `readable` was waits. The recording threads waited up to 74 ms, three at a time,
in `texture::staging` and `texture::is_staged`, behind another recording thread that held
the table of staging buffers. With the table locked, that thread took a piece of the
staging pool, or a buffer of its own, for a texture and zeroed it.

Now the staging buffer is made with the table let go. If another thread made one for the
same texture meanwhile, that one is used and this one released. Staging buffers let go
(the sweep, a texture the title released, `unstage`) are also released after the table
is let go. In the A/B (av161stg, 6 s phases) the steady world was the same with it and
without it: medians 40.0-52.3 ms with it, 46.8-62.9 without. Streaming phases were
shorter with it in four of five pairs. `VICTORY_STAGING_OUTSIDE=0` puts it back under
the lock.

### Each recording thread remembers the loose windows it was given (VICTORY_QUICK_LOOSE, on; runs av162prof and av163ql, 2026-11-29)

A profile of the world (av162prof, 3 ms samples from 200 to 280 s) put 13 % of the
recording threads' binding time in waits for a contended read lock, a third of it the
table of loose windows (`shadow::loose`). Nearly every ask finds its window there, but
eight threads that each take the read lock draw after draw all write its count of readers.

Now each thread remembers the windows it was given, with a count of how often one was let
go from the table. A remembered window is used while the count is the same, so the lock
is only taken for a new window or after windows were let go. The ones who let windows go
(the idle sweep, a window taken in place) count before they look at what to let go, and
the sweep looks again after counting. Read-only users of the table take its read lock.

In the A/B (av163ql, 6 s phases) the steady world was the same with it and without it
(medians 47.9-63.6 ms with it, 48.0-59.5 without), with no new faults.
`VICTORY_QUICK_LOOSE=0` turns it off.

### Slot holds taken only when they change, and views found remembered per thread (VICTORY_KEEP_REF and VICTORY_QUICK_VIEWS, on; runs av164keep and av165views, 2026-11-29)

Two more of the shared lines that the av162prof profile showed under binding:

- `HostHeap::keep`: every table slot filled took a COM hold of the buffer it shows and,
  when the slot held that buffer already, gave it back. The holds of the same few buffers,
  counted on by all eight recording threads, were 7 % of binding. `keep_ref` looks first
  and takes a hold only for another resource (`VICTORY_KEEP_REF=0`: as before).
- `view_at`: every slot read through a table took the read lock of the table of views,
  9 % of binding. Each thread now remembers what it found, by record words, with a count
  of how often entries were made stale (`forget`, under the lock, before the generations
  change). Views of placed memory never go stale: their shapes are only ever added to
  (`VICTORY_QUICK_VIEWS=0`: off).

Neither changed the steady world beyond the noise: av164keep medians 50.2-60.9 ms with,
50.9-54.6 without; av165views 51.2-53.7 with, 51.4-54.4 without. No faults.

### The title's page-mapping copies, again (runs av166prof, av167same, av168cps and av169later, 2026-11-29)

In the av166prof profile the title's thread that renders was busy 79 % of the time, 18 %
in its page-mapping copies (`CopyPageMappingsBatchX` to `xmem::map_alias`): an unmap and
a map of a 64 KB view for each page, in the queue of the address space's lock. What the
copies are, counted in av168cps: 3,500 pages a second in the world, 1.6 pages a range,
no page following the one before it in its section (so no run to map as one view), and
all destinations single-page views. Leaving alone a page that already shows what it is
asked to (av167same): 74 pages of 258,000, so dropped. The copies on a thread of ours
(`VICTORY_MAP_LATER=1`, av169later) again: steady medians 54.6 ms with it against 54.3
without, and the title's work per frame longer, so it stays off.

### What holds the steady frame at 1080p: the submitting thread, and the guards' lock (runs av166prof and av170beside, 2026-11-29)

In the steady world the submitting thread (`victory-submit`) works about as long as a frame
(the A/B lines' "that thread worked", 50-55 ms against frames of 50-55 ms): it sets the
pace. The title's recording threads are busy a quarter of the time, the five wide threads
a tenth, the title's own threads at most half. In av166prof the submitting thread's time
went to:

- refreshes on the wide threads, 33 %, 14 % of it waiting for the last of them;
- the host copies' updates (`Batch::update`), 16 %;
- the kernel's write watch (`GetWriteWatch`), about 10 %;
- copies of title memory (`copy_mapped`), 7 %;
- waits for the guards' lock (`watch::guards`, under `update_free`), 6 %.

The guards' lock is held 10-16 ms a frame in all, most of it in `guard` (watch.rs:1803)
while it makes runs of blocks read-only, and waited for 45-300 ms a frame summed over the
threads. The largest waits are the title's write faults (watch.rs:2738, 30-88 ms), then
`guard`'s own first look (1778). A frame makes 365-1,700 blocks read-only again and takes
400-550 write faults.

The title's writes put in beside the guards (`VICTORY_STORE_BESIDE=1` and
`VICTORY_COPY_BESIDE=1`, both off), A/B'd together in av170beside: the copies beside the
guards took a quarter of the faults away (137-182 a frame against 174-310), but the waits
and the frames stayed within the noise (steady medians 51.4-61.2 ms with either or both,
53.4-63.7 with neither). Both stay off.

### The guards' protection changes with the lock let go: no gain (runs av171unl and av172unl, 2026-11-29; not kept)

`guard()` makes the runs of blocks it reports written read-only with `VirtualProtect`,
and held the guards' lock all the while. The experiment (`VICTORY_GUARD_UNLOCKED`) noted
the runs as pending under the lock, let it go for the `VirtualProtect` calls, and took it
again to note them guarded and clean. Every other asking left a pending run alone.
Whatever opens blocks or changes their mapping waited for the pending runs it touched:
the title's write faults, our own writes, the kernel's reads, and the runtime's
remappings, splits and frees. The unit tests of the watch passed, ten times over for the
tests of many askers. Neither run showed a removed device, a panic or a lost write.

- **av171unl:** all the runs of one asking were noted done together. A title fault on
  one of them waited for all of them.
- **av172unl:** each run was done on its own.

In both runs the steady world was the same or slightly slower with it.

| av172unl, steady phases 26-35 | With it | Without it |
| --- | --- | --- |
| Frame medians | 35.5-53.7 ms | 37.0-48.0 ms |
| Wait for the guards' lock, per frame | 2.7-30 ms | 1.2-11 ms |
| Blocks made read-only, per frame | 150-630 | 125-330 |

Taking the lock once more per run costs more waits than the shorter holds save. The
guards' lock is not what holds the frame. The code is not kept.

### What the descriptor tables weigh on the frame: little (run av173slow, 2026-11-29)

A temporary switch made `State::tables` cost twice as much: after each call, the
recording thread spun for as long as the call had taken. In the A/B (6 s phases, 1080p)
the steady world went from 51.6 ms to 54.6 ms, the medians of phases 23-34 with one
outlier left out. The streaming phases moved by 0-30 ms either way, which is within
their noise. Making the tables cost nothing would so save about 3 ms a frame. Keeping
fresh tables from one list to the next would save perhaps half of that, and their
constant data is the list's own (copied at its submission). The profile agrees
(av166prof): the submitting thread does not wait for the recording threads. Its waits
are for flights, for the heaps' records and for the wide threads.

### What holds the frame at 1080p, by the card's own stamps (runs av174span, av175send and av176send, 2026-11-29)

(These three runs' binary still held the temporary switch of av173slow, and it was on:
the descriptor tables cost twice as much on the recording threads, about 3 ms more a
frame. Both arms of each A/B had it, so the comparisons stand. The submitting thread's
numbers are its own.)

With `VICTORY_CARD_SPANS=1` the card stamps the start and end of each submission. In the
steady world of av174span (frames of 43-45 ms) it worked 25-32 ms a frame. It stood
13-17 ms between submissions, nearly all of it while the submitting thread prepared the
next one. (The frame line's clock, which counts the system's hand-over too, said 70%
busy.) Our submitting thread (`victory-submit`) worked 42 ms a frame. The title's
threads waited 26 ms a frame at presents for it: with one frame allowed in the line,
the title needs about 18 ms of its own. So the submitting thread is the wall, with the
card behind it. Here is what that thread did in a frame:

| Part of the submitting thread's frame | ms |
| --- | --- |
| The lists' steps | 20 |
| ... of which refreshes | 11 |
| ... of which copies and fills | 3 |
| Copies in the card's memory | 7 |
| Asking the write watch | 5 |
| The title's bytes under flights' shader writes | 3.5 |
| Planning steps done on the card | 2.5 |
| Sending the lists | 2 |

In av166prof's samples the same thread's busy time went to these. Its waits are not
counted.

| In av166prof | Share of busy time |
| --- | --- |
| Refreshes on the wide threads (`shadow::wide`), its own part | 21% |
| The write watch (`ask_ahead`, `kernel_written`) | 12% |
| The title's bytes under flights' writes (`stale_under_flights`) | 7.6% |
| Steps (`take_steps`) | 6% |
| The driver | 6% |

`VICTORY_SEND_THREAD` moves 5-10 ms of that thread's work to another thread. Its A/B
was tried again now that the submitting thread is the wall. In av175send the steady
medians were 4.6 ms shorter with it on average. In av176send, where the card worked
35-40 ms a frame against 21-27 before, they were 1.2 ms longer. The submitting thread
worked about 2 ms less with it in both. It stays off.

For 30 frames a second both have to come down to 33 ms: the submitting thread from
42-50 ms, and the card from 25-40 ms. The card's work grows with the scene.

### Two submissions prepared at once: nothing to win as planned (runs av177join and av178probe, 2026-11-29)

The plan was to prepare a submission while the one before it is still being prepared,
where the two refresh no host copy in common. A temporary count (av178probe, steady
world) looked at each submission against the one before it. There were 17 submissions
a frame and 5,000 refreshes of host copies. Only 4.2 submissions touched no copy the
one before had refreshed, and 2.2 of those refreshed nothing at all. Nearly every
submission refreshes copies the last one did: the title's heap, its ring of constants.
So the two would wait for each other almost always.

Joining parts instead (`VICTORY_JOIN_PARTS`) prepares several as one where nothing done
for the later ones reads what the earlier ones write. Copies shared by both are fine
for it. In the A/B (av177join, 6 s phases) the steady medians were 49.3-53.7 ms with it
(51.0 on average) and 49.7-53.4 without (52.0). The submitting thread worked about
2 ms less. The long frames of the earlier runs did not come back: the streaming phases
were 99-148 ms with it, 116-137 without. It is off in the program, and
`scripts/play.ps1` turns it on (`VICTORY_JOIN_PARTS=8`, with `VICTORY_THIN=1`), as
before. The measuring script does too, so the runs above are of the real setup.

### Joined parts and the sending thread together (runs av179both and av180sendplay, 2026-11-29)

The four ways (av179both, 6 s phases, `VICTORY_JOIN_PARTS` and `VICTORY_SEND_THREAD` by
A/B) put joined parts alone ahead in the steady world. The medians were 53.7-56.4 ms
with neither, 49.6-51.2 with joined parts alone (what `play.ps1` does: 3-5 ms won),
50.8-54.7 with the sending thread alone, and 53.2-54.2 with both. Both together were
best in one streaming phase (50.1 against 76.2 for joined parts alone) and worst in
another (91.3 against 67.9).

So the sending thread was measured alone on top of joined parts (av180sendplay, 6 s
phases, eleven of each). The four steady pairs were 49.7 / 49.5, 48.4 / 50.4,
51.0 / 49.8 and 54.4 / 53.3 ms, without it and then with it. The sending thread took
5.6-8.0 ms a frame off the submitting thread, but that thread still worked as much as
before (45.6-48.1 ms without, 46.4-48.4 with), and the title waited for it at presents
as long. In streaming, the frames got shorter phase after phase whatever the switch,
since the world was still loading. Against the mean of the phases on either side,
with it was 2-18 ms better in three phases and even in three. It stays off: nothing
in the steady world, and another 6-7 ms of a core a frame.

Why the submitting thread does not get faster: what the sending thread takes off it
comes back as waiting. The thread is held by the title's pace (15-19 ms a frame at
presents, in both) and by the card behind it (29-38 ms of its own work a frame). It
runs as long as the frame because the frame waits for it and it waits for the frame,
not because one piece is too long.

### Where the card's time goes, and the submitting thread on a core (runs av181rec to av185few, 2026-11-29)

The frame recorder (`VICTORY_RECORD`) could not be used to look at one frame: the title
stopped at the start of the capture, on a write to address 0 in the image library
(av181rec). That is left for later.

So the card was timed by list instead. With `VICTORY_CARD_LISTS=1` (diagnostics
builds), a list of nothing but a timestamp goes ahead of each submission's lists and
one behind each of them. A list's time is from the stamp before it to its own, and
lists are named by the pipelines they bind (and those by the programs' names, logged
once each). In the steady world (av182lists, av183names) the card worked about 32 ms
a frame and stood idle about 20. That time is spread over many of the title's passes:
the biggest list, the final gather of the screen probes, took 2.25 ms a frame; the
lit materials 2.1; a heap defragmentation 1.8; ray budgeting and the irradiance
cache 1.5; shadow masks 1.3. Our own compare of what shaders may write came first, at
2.45 ms a frame, in 13 lists: 400-480 passes over 10,000-18,000 pieces of 64 KiB a
frame, which is bound by the card's memory. Taking all of it away would win 2-3 ms of
the card's time, not of the frame's, since the card already waits 20 ms a frame.

The submitting thread was then timed on a core (av184core: its cycles by
`QueryThreadCycleTime`, against the time it worked). In the steady world it worked
46-57 ms a frame, 37-43 of them on a core. The other 10 ms or so it waited for its
helpers, for locks, or for a core. The whole process used about 500 ms of processor
time a frame, half of the 20 cores. Fewer helpers (`VICTORY_WIDE_FEW`, three
threads; av185few, 6 s phases) were a little worse or even: the steady pairs were
47.8 / 51.5, 49.5 / 52.1, 51.3 / 51.9, 57.8 / 56.7 and 66.0 / 62.3 ms, all threads and
then three. So the helpers help a little, and crowded cores are not the wall.

What that says: the card is not the wall, the submitting thread is. Of its work on a
core, the refreshes of host copies are the biggest piece: 41-45 MB copied a frame in
12-14 ms, while 85% of the refreshes are known beforehand to copy nothing.

### The refreshes ahead of the steps, and more threads for them (runs av186front to av191eight, 2026-11-29)

A count of the refreshes a submission does ahead of its steps (av186front, steady world,
per frame) gave this. Finding the spans to refresh took 4.5-6 ms on the submitting
thread alone. Spreading the work over the threads took 12-16 ms as it went. Summed over
the threads, that was 30-43 ms for some 900 copies that copied something, 10-12 ms for
about 350 textures, and 7-8 ms for the 6,500 copies found to copy nothing.

The finding went over 15,000-23,000 of the lists' steps a frame (av187steps), about
100 ns each, and then joined them by copy. Each list now gets what its steps are to the
refreshes when it closes, on the title's recording thread: per copy, the range its
refreshes cover before the list gives it to shaders, and whether it does. The
submitting thread joins those instead (`VICTORY_FRONT_LISTS`, on; `=0` goes over the
steps as before). In the A/B (av188flists) it went over 5,300-6,400 copies a frame
instead of 10,000-12,000 steps, and its finding took 0.5-0.9 ms less. The frames did
not change beyond the noise.

The work spread over the threads is mostly waiting: the guards' lock was waited for
about 50 ms a frame summed over the threads. Even so, more threads help a little. With
`VICTORY_WIDE_THREADS` (kept threads, the submitting thread besides) set to 8 against
the 5 of before, by A/B in the same run:

| Run | Steady medians, 8 threads | 5 threads |
| --- | --- | --- |
| av189many | 49.0-53.4 ms (51.0 on average) | 48.7-56.1 (52.5) |
| av191eight | 51.6-62.4 (55.0) | 52.6-81.2 (62.2) |

With 8 the submitting thread worked 2-4 ms a frame less. With 11 (av190eleven) the
frames were longer than with 5 in four pairs of six: there are 8 fast cores, and the
title's threads want them too. The default is now two fifths of the logical processors,
2 to 8 (8 here, where it was a quarter, 2 to 6).

### The write watch and the title's bytes under flights, taken apart (runs av192once to av202pf, 2026-11-29)

The submission's one asking (`watch::ask_once`) now counts its own kernel calls
(av192once, steady world, per frame). Asking ranges together took 4-5 ms in about 140
`GetWriteWatch` calls, none refused. The rest one by one took 0.8-1.2 ms in about 90.
Each call takes about 20 microseconds, and the kernel serializes them. Putting the
ranges on several threads (av193askw, not kept) made the asking slower.

A timeline of six frames (av194tl) had the submitting thread's largest piece of its own
in "the title's bytes under flights' writes" (`stale_under_flights`), 3-6 ms a frame.
Counts in it (av195under to av199page, steady world, per frame):

- Going over the submission's 10,000-25,000 refreshes to find the 100-400 copies that
  shaders may be writing: 0.5-1.3 ms. Taking each list's spans from when it closed
  instead (`VICTORY_LIST_SPANS`, av197spans, not kept) saved nothing: the cost is per
  copy (about 4,500, each with a lock), not per refresh.
- Asking the journal about 100-550 ranges: 0.4-3 ms, with no kernel calls at all.
- The copies' locks: 0-1 ms of waiting.
- Comparing pages: 1-8 ms for 60-580 pages and 10,000-66,000 changed runs. About
  4.5 microseconds to read 4 KiB of title memory and 7 to find its changed words
  against the CPU's side.

At those speeds, 4 KiB is read at about 1 GB/s. A probe (av200probe) read a buffer
shared with the card at 16.7 GB/s, against 17.8 for the PC's own memory, so the CPU's
side is cached. `QueryWorkingSetEx` (av201ws) found every page compared in the process's
memory, so no page faults are involved. The pages are cold: other threads have pushed
them out of the caches, and each line is a wait for memory. Asking for the next page's
lines while one is compared (`VICTORY_UNDER_PREFETCH`, av202pf, not kept) took reading
from 4.0 to 2.3 microseconds a page and finding from 6.7 to 4.5. The compare as a whole
did not get faster (13 to 15 microseconds a page), and the frames did not either.
Comparing on several threads (`VICTORY_UNDER_WIDE`) is what `-Nvidia` turns off.

Fewer pages: a copy's pages are compared in the span from its first refresh in the
submission to its last. Comparing only those that a refresh meets
(`VICTORY_UNDER_REFRESHED`, av203ref, not kept) left out 0-2 pages a frame of 50-240.
The refreshes cover the span, so it was not too wide. The pages compared are those the
title wrote, in a range a flight declared it writes, that the submission reads. Fewer
than that would need to know which bytes the shaders will write, which the CPU learns
only once they did.

### The refreshes ahead of the steps: one piece holds each spreading, and the PC pages (runs av204long to av206mem, 2026-11-29)

The refreshes ahead of a submission's steps are spread over the threads (`refresh_front`):
some 40 spreadings a frame, 7-25 ms of the submitting thread's frame in the steady world.
The frame line now gives the longest piece of each spreading. Summed over a frame, those
pieces took 6-20 ms, about 70-80% of the spreading's time, and began 1-5 ms after it
(av204long). The work of a spreading is spread well enough; it waits for one piece.

Of those longest pieces (av205lf, steady world, per frame): 4.4 ms went to asking the
write watch and 4.2 to copying, and 4-7 of the 40 were textures. The longest piece of a
frame was often a refresh of 1-4 MB that copied almost nothing and asked the write watch
for 7-35 ms. That is the guards' lock and the page protections for view memory: about
30 ms a frame of waiting for the guards, summed over threads. Other longest pieces copied
0.3-0.8 MB in 30-106 ms.

Copies that slow are not memory speed. A record of the system's memory counters through
a run (av206mem) showed this. Before the world, 16-23 GB of the PC's 31.4 GB was free.
Within 30 s of the world's arrival, 0.5-2 GB was left. From then on the system read pages
back from disk all through the steady world: 50-5,000 reads a second, 300-60,000 pages a
second. The process had 28 GB private, 22.4 GB of it in memory; the page file had held up
to 10.4 GB. So a refresh, a texture look or a title thread now and then waits for a page
from disk.

Where the memory is, in the world (av206mem):

| What | MB |
| --- | --- |
| The PC's memory shared with the card, in use | 6,862 |
| Host copies of title memory (CPU side), of them windows outside buffers | 3,545 (2,616) |
| Host textures (in the card's memory) | 6,352 |
| Our own allocations | 1,785 |
| Host lists' scratch memory | 422 |
| Shader containers and translations | 401 |

The card's own memory had 1.5 GB to spare (9,670 MB in use of 11,176).

Starting the copies whose last refresh took longest first, ahead of the textures
(`VICTORY_LONG_FIRST`, av205lf, not kept), changed nothing. The longest piece began
3.1 ms after its spreading with it and 3.0 without, and spreadings took 15.9 ms
against 16.7. Which piece is longest changes from one submission to the next.

### The PC's memory: host lists held for nothing (runs av207lists to av209idle, 2026-11-29)

The memory map of av206mem, in the world (MB committed, in memory):

| Kind | Committed | In memory |
| --- | --- | --- |
| Mappings at host addresses with no file (our views of the title's page sections, below) | 7,233 | 5,160 |
| Process heap segments | 5,071 | 4,851 |
| Views of the title's pages | 5,193 | 3,141 |
| Write-combined | 12,688 | 2,972 |
| Other private allocations of 1 MB and more | 3,302 | 2,826 |
| The title's heaps | 4,671 | 1,921 |
| Windows of title memory | 1,784 | 1,528 |

The write-combined allocations are mostly not the PC's memory. 106 of them are 64 MB, the
same count as the texture blocks in the card's memory (5,568 MB of textures and 384 MB of
staging, `pool.rs`). The driver maps those blocks into the process. Our own allocations
are about 1 GB of the heap's 4.9 GB. The rest belongs to the graphics runtime and the
driver, and it grew with the host lists. When the world arrived, the lists went from 832
to 1,783 and the heap grew by 2 GB.

A new line on the memory log says where the host lists alive are (av207lists, steady
world). There were about 2,050 of them:

- 150-280 kept idle.
- 950 held by lists of the translating threads (`VICTORY_THIN=1`). Of those, 150-320 sat
  unused in the pool of such lists.
- About 900 in flight or waiting out the bury lag.

A submitted list was given a new host list right away, for its next recording. A list of
the translating threads keeps it until the title resets its list and a new recording takes
the list from the pool. That is most of the 950.

Each host list is two command allocators. An allocator keeps the memory of the longest
recording it ever held.

Now such a list gets its host list only when a recording begins (`thin::back_list`,
`list::give_host`). `VICTORY_BACK_HOSTS_LATE=0` turns that off.

In av208late, against av207lists:

| | av207lists | av208late |
| --- | --- | --- |
| Host lists alive | 2,082 | 1,730 |
| Process heap (MB) | 5,089 | 4,614 |
| Private (GB) | 28.1 | 27.2 |
| Pages read in a second, steady world (mean) | 7,013 | 4,479 |
| Frame medians (ms) | 81-86 | 79-86 |

Lists made a frame stayed at 0.3, and frames did not change. The page reads are noisy from
one run to the next.

Fewer idle host lists (`VICTORY_IDLE_LISTS=128` against 512, av209idle, not kept) cut
another 130 lists. But the host then made 15 lists a frame, which took 16.6 ms, and frames
went to 104-150 ms. That agrees with the note at `IDLE_MOST`.

What the driver keeps for each kind of object, measured on its own (`texture.rs`
`driver_heap_costs`, RTX 5070 Ti Laptop, per object):

| Object | Heaps (KB) | Private beside its own bytes (KB) |
| --- | --- | --- |
| Texture placed in a block | 5.8 | 6.0 |
| Texture committed | 5.5 | 70 |
| Shared buffer | 4.0-4.5 | 6-9 |
| Upload buffer | 3.9 | 4.3 |
| Command allocator, nothing recorded | 3.2 | 3.6 |
| Command list on an allocator already used | 21.5 | 228 |
| Host list (an allocator and a list), new | 477 | 699 |
| The same after 4,000 copies recorded | +152 | +689 |

So the 46,000 host textures cost the heap about 270 MB. The host lists cost much more. An
allocator's first recording takes some 450 KB of the heap, and the allocator keeps that and
whatever more its longest recording took.

A list's prelude had an allocator of its own. A prelude runs the texture transitions and
twin copies a list needs before it. It is recorded at submission, when the list is closed,
and reset with the list once both have run. Now it records into the list's own allocator,
after the list's commands (`VICTORY_PRELUDE_SHARED=0` turns that off).

In av211pre, in the world, against av208late:

| | av208late | av211pre |
| --- | --- | --- |
| Heap (MB) | 4,614 | 3,899 |
| Private (GB) | 27.2 | 26.7 |
| Last steady frame medians (ms) | 79-86 | 80-88 |

1,550 preludes were made either way. One run with it (av210pre) had the world arrive late
and its phases fell in the loading. The world now arrives 140-150 s into a run against
117-128 s before av209idle, with or without the change.

The memory log now also says where the lists that are not idle or held by the translating
threads are (av212line). Of about 1,800 host lists, 0-80 were in flights not settled. 720-830
were in the 64 settled flights waiting out the bury lag, some 12 a flight. They had run. They
waited only so that nothing they named (upload memory, host copies, textures, scratch
chunks) was let go before the bury lag was over. The bury lag came after device losses
(a0b4909d).

Now a list that ran is reset after 8 settled flights and goes back to the idle ones
(`VICTORY_LIST_LAG=<n>`; `=64` as before). What it named is moved out of it at the reset and
kept until the 64 flights are over, as before (`list::Held`, `host::Kept`). Only its command
allocator and list are used again sooner.

In the world, against a run with `VICTORY_LIST_LAG=64` on the same build (av214lag64):

| | av214lag64 | av213lag |
| --- | --- | --- |
| Host lists alive | 1,777 | 1,115 |
| Process heap (MB) | 3,862 | 3,273 |
| Private (GB) | 26.1-27.0 | 25.3-25.6 |
| Frame medians, first world phases (ms) | 49-67 | 55-67 |
| Lists reset a frame (ms) | 22.9 | 6.3-7.1 |

No device was lost. Both runs were slower than av212line late in the world: the PC had
2 GB less free from the start (21.4 GB against 23.4 GB), and both ended with about 1 GB
free. The frame medians late in the world, 94-180 ms, came out the same either way.

Then the host lists of the translating threads' lists (av215backs, av216inuse). Of those
lists, 290-340 sat unused in their pool and held no host list. The 650-700 given to
recordings held 530-580 host lists, and 429 of them had held theirs for more than 2 s, a
count that did not move.

A title list is made open and the title closes it at once. The title makes some 630 lists at
its start, and many of them it never resets again. Each such recording was a reset and a
close, and it got a list of ours, and that list a host list, whose allocator took its first
recording's 450 KB of the driver's heap.

Now a recording with nothing but its reset in it gets no list of ours. It is left out of the
submission it is in, which runs nothing anyway (`VICTORY_THIN_EMPTY=0` turns that off).

In av217empty, against av216inuse:

| | av216inuse | av217empty |
| --- | --- | --- |
| Host lists alive | 1,060 | 625-639 |
| Lists of the translating threads made | 987 | 517 |
| Given to recordings, holding a host list for more than 2 s | 429 | 4 |
| Process heap (MB) | 3,250 | 3,050 |
| Private (GB) | 25.0-25.5 | 25.4-26.0 |
| Frame medians, late world phases (ms) | 49-96 | 84-102 |

The heap went down by the 470 KB each of those allocators had. The private memory and the
frames are within the noise between runs (the PC had 20.8 and 21.5 GB free at the start).

The memory still in reach:

- The heap's 2.0 GB that is the runtime's and the driver's.
- 120-300 idle host lists and some 100 held by recordings, against 1,800 before av208late.
- The memory shared with the card (below).

### The PC's memory shared with the card: finer windows (runs av218inplace to av221grid256, 2026-11-29)

The 7.2 GB of mappings with no file at host addresses are not the buffers shared with the
card. They are our views of the title's page sections, each whole (`inplace::beside`):
710 MB, 185 MB and 6,236 MB, made at the start. They show the title's own pages, which are
there anyway, so they are no memory of ours.

What is ours is what the memory counters call shared with the card, in use: 6.6 GB in
av217empty. Of that, host copies of title memory were 4.0 GB, and 3.1 GB of those were
windows outside buffers.

Title memory read in place, with no host copy (`VICTORY_INPLACE=1`, av218inplace, not
kept), took only 79 windows of 372 MB. The others are in view memory. The census
(`VICTORY_INPLACE_PROBE=1`, av219census) says why. Of the windows' 3,568 MB, 2,484 MB
have unmapped pages and 176 MB are scattered pages. The title shows its pool 64 KiB at a
time: 120,033 of its 120,039 views are one page. A placed buffer can stand only over one
run of a section, and tile mappings into such a heap remove the device. So view memory stays
copied.

Windows are cut on a 4 MiB grid, and of their 3,084 MB only 1,982 MB were ever copied. Two
switches already existed for that, never measured in the world. `VICTORY_WINDOW_KB` cuts
the windows of asks with a length on a finer grid. `VICTORY_WINDOW_TAILS` starts the window
of an ask without a length (a root view, 2,248 MB of them) at the ask, not at the 4 MiB
line below it.

In the world, against av217empty:

| | av217empty (4 MiB) | av220tails (1 MiB, tails) | av221grid256 (256 KiB, tails) |
| --- | --- | --- | --- |
| Windows outside buffers | 735, 3,084 MB | 1,624, 2,502 MB | 3,355, 2,172 MB |
| Host copies of title memory (MB) | 4,005 | 3,422 | 3,092 |
| Shared with the card, in use (MB) | 6,630 | 5,674 | 5,633 |
| Private (GB) | 25.7 | 24.9 | 24.6 |
| Frame medians, late world phases (ms) | 84-102 | 51-86 | 67-111 |

The frames came out right. On 256 KiB the memory shared with the card went down no further
and there were twice the windows. Now both are on by default, on 1 MiB
(`VICTORY_WINDOW_KB=4096` and `VICTORY_WINDOW_TAILS=0`: as before).

On finer windows the driver's private blocks of 32 MB grew from 44 (1,320 MB) to 138
(2,878 MB). Smaller shared buffers are carved out of those blocks rather than given
mappings of their own, so part of what left the mappings shows up there.

### Faces that do not move: the title's view heap, constants off 256, and what is left (runs av232vis to av272nomirror, 2026-11-30)

In cutscenes and in the world the faces keep one expression: the eyes move (bones), the
mouths and brows do not. The voices play.

How the title moves a face. Lip sync from the voice (the speech set-up that looks for the
line's sound, then its lip animation in the same sound file) runs a handful of times a
session and finds a default sound object, not the speaker's: it is not what animates the
cutscenes. Those faces are deformed on the card. A small graph network of compute
programs (`Formula`, `Clamp`, `Zero`, `Gather`, `VecMat`, `TransposeVecMat`, `Concat`
operations, 4.7 MB of weights, a 24 MB scratch buffer) turns the frame's animation
controls (27 KB the CPU writes) into a 1 MB output. `BlendshapeTranslationsHSSGraph`
`OutputExtract` turns that into the vertex offsets (2.7 MB), then sticky lips, normals,
and the skinning of the head. Skipping the extraction removes the face's skin (only eyes
and teeth stay), so that pass builds the face. Skipping every graph operation at once
changes nothing: what the extraction reads does not depend on the network here.

1. **The title's view heap is larger than NVIDIA's cap.** It makes one heap of 327,680
   persistent slots, 32,768 more and a pool of 216 blocks of 4,096 slots it hands out
   afresh each frame: 1,245,184 views. NVIDIA hosts cap shader-visible heaps at
   1,000,000; past the cap the slots read null, and a frame's views lie anywhere in the
   pool. The block count is a constant in the title's code (one byte at image offset
   `0x43a4864`, `0xd8` = 216). `VICTORY_TITLE_PATCH=0x43a4864=d8:5c` makes it 92, and
   the heap fits (`-Nvidia` sets it). The title ran the same; the faces did not change.
   `VICTORY_TITLE_PATCH` checks the old bytes, so another build is left alone.
2. **Constant buffer views off 256 bytes, made null.** The heap holds constant buffer
   views at addresses on 16 or 32 bytes; the host wants 256 and they were made null
   (one warning, once). They now get copies of their own in upload memory
   (`descriptor::host::constant_mirror`), filled when made and brought up to date at
   submissions: a new one at every submission of its first frames, the others 256 KiB a
   submission, and given back when the title's slot holds another view. All 58,000 at
   every submission (16 MB) took the frame rate down; this way the run reached the same
   frame as without them (5,127 against 5,041). `VICTORY_CONSTANT_MIRRORS_MB=0` turns
   them off. It did not move the faces: the graph operations read their constants
   through a table, which draws copy per draw (4,673 items for `Gather`, not 0).
3. **What is left.** On the card, the 24 MB scratch and the 1 MB output never differ
   from what they held before the lists ran (268 compares of the relay, 0 pieces
   changed), while other copies do change, so the compare works. Keeping those buffers
   off the card (in the PC's memory) changes nothing either. So the operations run and
   write values equal to what is there, most likely zeros from zero inputs. The next
   place to look is the inputs of the first operations: the 27 KB of controls, which
   `Formula` both reads and writes, triple-buffered.

## What is next

0. The guards' lock (`watch.rs`): held 10-20 ms a frame in the world, most of it by the
   look at a range's blocks before a refresh (`watch.rs:1778`, 6-9 ms with the protection
   changes inside) and by the title's own faults on guarded blocks (`:2713`, 450-600 a
   frame, 5 ms). The refreshing threads spend about 40% of their busy time waiting for it,
   the submitting thread 6%, and the title's threads stand behind it when they fault.
   Taking the protection changes out of the lock did not help (av171unl, av172unl,
   above); locks by region of the address space are what is left, with less to win than
   it looked.

1. The submitting thread at 1080p: it works as long as a frame (42-50 ms), and the title
   waits for it at presents (av174span, above). Its pieces are each 5-20% (refreshes,
   copies in the card's memory, the write watch, the title's bytes under flights). So
   preparing two submissions at once does not apply: consecutive submissions nearly
   always share host copies (av178probe). With joined parts on (as `play.ps1` has them),
   the sending thread adds nothing in the steady world (av180sendplay). What is left is
   making each piece cheaper, the refreshes first (12-14 ms a frame on a core, 41-45 MB).
   The card is not the wall: it works about 32 ms a frame and waits 20 (av183names).
   The write watch is about 20 microseconds a kernel call, about 230 calls a frame. The
   title's bytes under flights are bound by memory (av199page to av202pf, above), and the
   pages compared are already only those the submission reads (av203ref, above). The
   refreshes wait for their longest piece, which waits for the guards or for pages from
   disk (av204long to av206mem, above).
1b. The PC's memory: in the world the system pages all the time (av206mem, above). Less
   memory of ours (the 6.9 GB shared with the card, the 3.5 GB of host copies) is now a
   matter of frame times too, not only of fitting.
2. The title's recording threads at 1080p: the descriptor tables weigh about 3 ms a
   frame (av173slow, above), so keeping them across lists is worth 1-2 ms at most. The
   preparing thread again (`VICTORY_SEND_THREAD` is ready for when it is the wall).
3. The card: our compare of what shaders may write (2.45 ms a frame, 10,000-18,000
   pieces), and the passes that run for nothing without rays. Only once the card waits
   less than it does now.
4. Stalls: 270-660 s of a session were full of frames over 200 ms, almost all while new
   pipelines were made. `victory warm`, and a quarter of the workers for the slow ones.
5. Outdoor flicker: suspected to be one bad indirect record that uses up its list's
   budget, so that every later draw of it is empty. The log's frame line counts them;
   `VICTORY_INDIRECT_REST=0` is the experiment.
6. Memory, 40-46 GB private: lists' allocators 9 GB, windows 7, uploads 4
   (`VICTORY_MEMORY_MAP=1` lists it).

## The other repositories, compared

Read up to 2026-11-25: Marvisak/VIctory, fxceless/victory-fork, DexNom/VIctory,
Belobug/VIctory-Belobug-AMD, FQY55kai/ZJOU-VICTORY. What was taken is in the history,
each commit naming its source. In short:

- Marvisak's commits hardly apply any more; nearly all of what they fix is here, often
  another way. Taken: nearest normalized codes, d16 views, shader model flags.
- fxceless: the base. Newest taken: texture read-back, small buffers on the card, hashes
  over a buffer's own bytes.
- DexNom: thread counts of ray dispatches, cube gradients, joined sparse ranges.
- Belobug: pipeline workers for screen passes, the ambient stand-in's idea, pipeline and
  constant buffer bookkeeping (romainhedouin).
- ZJOU: render targets not set again; some shader corrections are being looked at.
