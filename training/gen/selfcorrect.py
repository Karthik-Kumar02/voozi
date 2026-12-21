#!/usr/bin/env python3
"""Scripted self-correction cleanup targets (no teacher, no network, seeded). Only our own templates and slot lists.
python3 -I training/gen/selfcorrect.py --n 700 --seed 21 --out training/data/selfcorrect.jsonl
python3 -I training/gen/selfcorrect.py --selftest
Each line: {id, topic, kind: "self-correction", lang, target_roman, raw_roman, sc: "pos"|"neg", marker?}.
target_roman is the gold. raw_roman is the same sentence as speech-to-text would give it (lowercase, no marks), with the
retracted part and the marker for "pos" rows. build_dataset.py uses raw_roman as the raw side and corrupts it a little more.
"neg" rows use the marker words normally, so raw and gold hold the same words."""
import argparse, json, os, random, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, HERE)  # -I drops the script dir from sys.path
import contamination

LANGS = [("en", 45), ("hinglish", 35), ("en-in", 20)]
NEG_SHARE = 0.25
MARK_EN = ["actually no", "no wait", "wait no", "sorry", "I mean", "no I mean", "scratch that", "make that", "rather", "or rather"]
MARK_HI = ["nahi sorry", "nahi nahi", "matlab", "ruko", "nahi wait", "I mean", "sorry"]
PARTICLES = {"ko", "se", "par", "pe", "tak", "ka", "ki", "ke", "to", "at", "on", "for", "in", "by"}
STYLES = [("immediate", 35), ("tail", 25), ("late", 20), ("full", 20)]

NAMES = """Aarav Aditi Akash Amrita Anil Anika Arnav Bhavna Chirag Deepa Devika Dhruv Esha Farhan Gauri Harsh Ishaan Jaya Kabir
Kavya Kunal Lakshmi Mohan Naveen Nikhil Omkar Pallavi Pranav Radhika Rajat Riya Sahil Samir Sara Shreya Siddharth Tanvi Tarun
Uday Vandana Varun Vedant Yash Zoya Alex Ben Chloe Daniel Emma Frank Grace Henry Ivy Jack Laura Maya Noah Olivia Paul Quinn Ruth
Sam Tina Victor Wendy""".split()
DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
DAYS_EN = DAYS
DAYS_HI = DAYS + ["kal", "parso", "aaj"]
TIMES = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "1:30", "2:45", "3:15", "4:30", "5:30", "6:15", "7:45", "8:30",
         "9:30", "10:15", "11:45", "12:30", "7 pm", "9 am", "6 pm", "8 am", "noon", "midnight", "half past six", "a quarter to five"]
TIMES_H = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "1:30", "2:45", "3:15", "4:30", "5:30", "6:15", "7:45", "8:30",
           "9:30", "10:15", "11:45", "12:30"]
AMOUNTS = ["120 dollars", "450 dollars", "75 dollars", "900 dollars", "35 dollars", "2500 dollars", "18 dollars", "640 dollars",
           "1500 dollars", "60 dollars", "320 dollars", "85 dollars", "12 pounds", "40 pounds", "250 pounds", "95 euros", "700 euros",
           "30 euros", "65 euros", "180 euros", "410 pounds", "8 dollars", "22 dollars", "135 dollars"]
AMOUNTS_IN = ["500 rupees", "1200 rupees", "800 rupees", "350 rupees", "2400 rupees", "150 rupees", "999 rupees", "4500 rupees",
              "60 rupees", "1800 rupees", "7000 rupees", "275 rupees", "3 lakh", "2 lakh", "5 lakh", "50 thousand", "20 thousand",
              "Rs 600", "Rs 1100", "Rs 250", "Rs 3200", "Rs 90", "Rs 5000", "Rs 780"]
COUNTS = ["two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "twelve", "14", "15", "16", "18", "20", "24", "25",
          "30", "40", "50", "35", "28", "22", "11"]
PLACES = ["the airport", "the central station", "Bandra", "the main gate", "Koramangala", "the cafe downstairs", "Pune", "Jaipur",
          "the front desk", "the parking lot", "Whitefield", "the library", "Andheri", "the warehouse", "Sector 21", "the clinic",
          "Connaught Place", "the north entrance", "Indiranagar", "the lobby", "Mumbai", "Hyderabad", "Chennai", "Kochi", "Goa",
          "the bus stand", "Powai", "Salt Lake", "the old market", "the terrace", "Gurgaon", "Noida", "Lucknow", "the second floor"]
PLACES_HI = ["ghar", "office", "station", "mall", "Bandra", "Pune", "Delhi", "Jaipur", "Mumbai", "Andheri", "Indiranagar", "Goa",
             "Kolkata", "Chennai", "Lucknow", "Noida", "Gurgaon", "Powai", "Whitefield", "Hyderabad", "airport", "bazaar", "college",
             "hospital", "Dadar", "Thane", "Koramangala", "Surat"]
OBJECTS = ["red folder", "blue pen", "charger", "laptop bag", "projector", "extension cord", "water bottle", "umbrella", "spare key",
           "printer cable", "yellow notebook", "power bank", "headphones", "name tag", "whiteboard marker", "tripod", "black jacket",
           "passport copy", "lunch box", "steel flask", "camera lens", "wall clock", "stapler", "desk lamp", "sketchbook", "gift box",
           "bike helmet", "visiting cards", "gym bag", "sunglasses"]

# (lang, kind, gold template with one {} slot)
FRAMES = [
    ("en", "name", "Please forward the deck to {} before lunch."), ("en", "name", "Tell {} the keys are on the shelf."),
    ("en", "name", "I will ask {} about the budget."), ("en", "name", "Invite {} to the planning session."),
    ("en", "name", "The package is for {} at reception."), ("en", "name", "Is {} joining us for the offsite?"),
    ("en", "day", "Let's push the review to {}."), ("en", "day", "The dentist can see me on {} morning."),
    ("en", "day", "We ship the update on {} evening."), ("en", "day", "Our standup is moved to {} this week."),
    ("en", "time", "Set an alarm for {} tomorrow."), ("en", "time", "The train departs at {} sharp."),
    ("en", "time", "Dinner reservations are at {} tonight."), ("en", "time", "Schedule the interview for {} today."),
    ("en", "time", "Can we move the call to {}?"),
    ("en", "amount", "The deposit is {} and it is non refundable."), ("en", "amount", "Transfer {} to the vendor account today."),
    ("en", "amount", "The quote came to {} including tax."), ("en", "amount", "Can you lend me {} until Friday?"),
    ("en", "place", "Drop the parcel at {} on your way."), ("en", "place", "We are heading near {} for coffee."),
    ("en", "place", "My cousin lives in {} now."), ("en", "place", "Is the event at {} or somewhere else?"),
    ("en", "count", "Please print {} copies of the agenda."), ("en", "count", "We need {} chairs in the conference room."),
    ("en", "count", "Order {} sandwiches for the team lunch."), ("en", "count", "How about {} tickets for the show?"),
    ("en", "object", "Bring the {} to the workshop."), ("en", "object", "I left my {} in the car."),
    ("en", "object", "Can you pack the {} before we leave?"),
    ("en-in", "name", "Ask {} to send the biryani order by noon."), ("en-in", "name", "Please call {} aunty about the puja."),
    ("en-in", "name", "{} will handle the GST filing this quarter."),
    ("en-in", "place", "The wedding hall is in {} this time."), ("en-in", "place", "Our cab will pick you up from {}."),
    ("en-in", "place", "Can you book a table at {} for Sunday brunch?"),
    ("en-in", "amount", "The tailor charged {} for the blouse."), ("en-in", "amount", "Add {} to the chit fund this month."),
    ("en-in", "day", "The puja is fixed for {} morning."), ("en-in", "day", "We are going to the temple on {}."),
    ("en-in", "time", "The bus to Mysore leaves at {} sharp."), ("en-in", "time", "The muhurat is at {} in the morning."),
    ("en-in", "count", "Buy {} kilos of rice from the market."), ("en-in", "count", "We have invited {} relatives for the function."),
    ("en-in", "object", "Pack the {} for the train journey."), ("en-in", "object", "My sister wants the {} for the sangeet."),
    ("hinglish", "name", "{} ko bata dena ki meeting cancel ho gayi hai."), ("hinglish", "name", "Yeh file {} ko bhej do."),
    ("hinglish", "name", "{} abhi office mein hai."), ("hinglish", "name", "Kal {} ka birthday hai."),
    ("hinglish", "name", "Maine {} se baat kar li hai."), ("hinglish", "name", "Kya {} aaj aa raha hai?"),
    ("hinglish", "day", "Hum {} ko milenge."), ("hinglish", "day", "Meri chutti {} se shuru hogi."),
    ("hinglish", "day", "Doctor ne {} ka appointment diya hai."), ("hinglish", "day", "Delivery {} tak aa jayegi."),
    ("hinglish", "day", "Kya {} ko free ho?"),
    ("hinglish", "timeh", "Dinner {} baje hoga."), ("hinglish", "timeh", "Train {} baje ki hai."),
    ("hinglish", "timeh", "Class {} baje shuru hogi."),
    ("hinglish", "amountin", "Bijli ka bill {} aaya hai."), ("hinglish", "amountin", "Usne {} maange hain."),
    ("hinglish", "amountin", "Kiraya {} hai is mahine."), ("hinglish", "amountin", "Sirf {} mein ho jayega?"),
    ("hinglish", "placehi", "Main {} mein hoon abhi."), ("hinglish", "placehi", "Gaadi {} ke bahar khadi hai."),
    ("hinglish", "placehi", "Hum {} jaa rahe hain weekend pe."), ("hinglish", "placehi", "{} ka rasta kaunsa hai?"),
    ("hinglish", "count", "Mujhe {} samose chahiye."), ("hinglish", "count", "Ghar mein {} log aa rahe hain."),
    ("hinglish", "count", "{} tickets book kar do."),
    ("hinglish", "object", "Mera {} kahin kho gaya hai."), ("hinglish", "object", "Zara {} utha do yahan se."),
    ("hinglish", "object", "Kal {} le aana."), ("hinglish", "object", "Tum {} laaye ho kya?"),
]
POOLS = {"name": NAMES, "day": None, "time": TIMES, "timeh": TIMES_H, "amount": AMOUNTS, "amountin": AMOUNTS_IN, "count": COUNTS,
         "place": PLACES, "placehi": PLACES_HI, "object": OBJECTS}

# negatives: the marker words used normally. {N} name {D} day {T} time {O} object {P} place {C} count
NEG = {
    "en": [
        "I actually liked the {O} from {N}.", "Sorry, I missed your call at {T}.", "Sorry {N}, I missed your message yesterday.",
        "No, we cannot ship on {D}.", "No, {N} did not approve the {O}.", "I mean it, send the {O} today.",
        "I mean, the {O} is fine as it is.", "Wait for me at {P}.", "Wait until {D} before you reply to {N}.",
        "Actually, I prefer the {T} slot.", "It was actually {N} who booked the table at {P}.", "Don't scratch that {O}, it is new.",
        "Make that {O} bigger, please.", "I would rather walk to {P} than take a cab.", "{N} would rather leave on {D}.",
        "There was no wait at {P} on {D}.", "Wait, is {N} coming on {D}?", "Sorry about the delay on the {O}, {N}.",
        "I am sorry for the confusion about {D}.", "No, I did not send the {O} to {N}.", "Actually, can you check the {O} again?",
        "I mean to call {N} on {D}.", "What I mean is, the {O} needs more time.", "{N} actually lives in {P} now.",
        "No one has seen the {O} since {D}.", "No problem, I will be at {P} by {T}.", "Wait for the {O} to arrive before you leave.",
        "It rains rather often in {P} during the summer.", "Sorry, who is {N} again?", "I actually need {C} more days to finish the {O}.",
        "Sorry to bother you, {N}, but the {O} is missing.", "No thanks, I already have the {O}.",
    ],
    "en-in": [
        "Sorry {N} aunty, we cannot attend the puja on {D}.", "I actually love the sweets from {P}.", "No, the caterer is not coming on {D}.",
        "Wait for the baraat near {P}, {N}.", "I mean it, the {O} is for {N}.", "Sorry, I missed the muhurat call at {T}.",
        "Actually, {N} is bringing the {O} to the function.", "We would rather stay in {P} for the festival.",
        "No wait at all at {P} for the darshan on {D}.", "Make that {O} ready before the guests arrive.",
        "I mean, {N} is coming only for {C} days.", "Sorry, the {O} is not available at {P}.",
        "No, I did not pay the tailor on {D}.", "Wait, did {N} reach {P} yet?", "Sorry {N}, the {O} is at {P}.",
        "Actually, {N} ji said the {O} is ready.", "No {N}, the sweets are for {D}.", "I mean, {N} bhaiya, not the {O}.",
        "Wait outside {P} until {N} comes.", "Sorry, but the rent is due on {D}.", "{N} rather likes the food at {P}.",
    ],
    "hinglish": [
        "{N}, iska matlab kya hai?", "Matlab tum {D} ko nahi aa rahe?", "Matlab {N} ko pata hi nahi tha?",
        "Ruko, main {N} ko call karta hoon.", "Ruko zara, {O} dhoondh leta hoon.", "Ruko, {P} aa gaya kya?",
        "Sorry yaar, main {D} ko nahi aa paunga.", "Sorry {N}, tumhara message der se dekha.", "Sorry, {O} mere paas nahi hai.",
        "Actually, {N} ko yeh pehle se pata tha.", "Actually, mujhe {O} pasand aaya.", "Nahi nahi, koi dikkat nahi hai {N}.",
        "Nahi, main {D} ko free nahi hoon.", "I mean it yaar, {O} kal tak chahiye.", "Wait karo, {N} abhi aa raha hai.",
        "Hum {P} pe wait kar rahe hain.", "Matlab {O} ka kya karna hai ab?", "Sorry bhai, {T} baje ki meeting miss ho gayi.",
        "Nahi {N}, woh {O} mera nahi hai.", "Actually, {P} ka mausam bahut accha hai.", "Ruko, {N} bol raha hai kuch.",
        "I mean, {D} ko {P} jaana theek rahega.", "Iska matlab {N} ne sab dekh liya.", "Sorry, {C} log aur aa rahe hain {D} ko.",
    ],
}
NEG_SLOT = {"N": "name", "D": "day", "T": "time", "O": "object", "P": "place", "C": "count"}

def pool(kind, lang):
    if kind == "day":
        return DAYS_HI if lang == "hinglish" else DAYS_EN
    if kind == "time" and lang == "hinglish":
        return TIMES_H
    if kind == "place" and lang == "hinglish":
        return PLACES_HI
    return POOLS[kind]

def rawify(s):
    return re.sub(r"\s+", " ", re.sub(r"[.,?!;]", " ", s.lower())).strip()

def capfirst(s):
    return s[:1].upper() + s[1:]

def pick(rng, table):
    return rng.choices([k for k, _ in table], [w for _, w in table])[0]

def positive(frame, old, new, marker, style, rng):
    lang, kind, tpl = frame
    pre, post = tpl.split("{}")
    pre_w, post_w = rawify(pre).split(), rawify(post).split()
    o, n, m = old.lower(), new.lower(), marker.lower()
    tail = pre_w[-rng.choice([1, 2]):] if pre_w else []
    if style == "tail" and not tail: style = "immediate"
    if style == "late" and not post_w: style = "immediate"
    if style == "full" and (len(post_w) > 5 or not pre_w): style = "immediate"
    if style == "immediate": parts = pre_w + [o, m, n] + post_w
    elif style == "tail": parts = pre_w + [o, m] + tail + [n] + post_w
    elif style == "late":
        part = post_w[:1] if post_w[0] in PARTICLES and rng.random() < 0.6 else []
        parts = pre_w + [o] + post_w + [m, n] + part
    else: parts = pre_w + [o] + post_w + [m] + pre_w[-3:] + [n] + post_w
    return capfirst(tpl.replace("{}", new)), " ".join(" ".join(parts).split())

def generate(n, seed):
    rng = random.Random(seed)
    n_neg = round(n * NEG_SHARE)
    quota = {l: n * w // 100 for l, w in LANGS}
    quota["en"] += n - sum(quota.values())
    out, keys, pairs = [], set(), set()
    for lang in [l for l, _ in LANGS]:
        want_neg = round(quota[lang] * NEG_SHARE)
        want_pos = quota[lang] - want_neg
        frames = [(i, f) for i, f in enumerate(FRAMES) if f[0] == lang]
        marks = MARK_HI if lang == "hinglish" else MARK_EN
        made, tries = 0, 0
        while made < want_pos:
            tries += 1
            assert tries < 100000, f"cannot make {want_pos} {lang} positives"
            fi, f = frames[tries % len(frames)]  # a frame with few distinct golds (weekdays) just runs dry
            p = pool(f[1], lang)
            old, new = rng.sample(p, 2)
            style, marker = pick(rng, STYLES), rng.choice(marks)
            gold, raw = positive(f, old, new, marker, style, rng)
            k = contamination.key(gold)
            if (fi, old, new) in pairs or k in keys:
                continue
            pairs.add((fi, old, new)); keys.add(k)
            out.append({"topic": f"selfcorrect-pos-{fi}", "kind": "self-correction", "lang": lang, "target_roman": gold,
                        "raw_roman": raw, "sc": "pos", "marker": marker})
            made += 1
        tpls, made, tries = NEG[lang], 0, 0
        while made < want_neg:
            tries += 1
            assert tries < 100000, f"cannot make {want_neg} {lang} negatives"
            ti = tries % len(tpls)
            gold = tpls[ti]
            for ch, kind in NEG_SLOT.items():
                if "{" + ch + "}" in gold:
                    gold = gold.replace("{" + ch + "}", rng.choice(pool(kind, lang)))
            gold = capfirst(gold)
            k = contamination.key(gold)
            if k in keys:
                continue
            keys.add(k)
            out.append({"topic": f"selfcorrect-neg-{lang}-{ti}", "kind": "self-correction", "lang": lang, "target_roman": gold,
                        "raw_roman": rawify(gold), "sc": "neg", "marker": ""})
            made += 1
    rng.shuffle(out)
    for i, r in enumerate(out):
        r["id"] = f"sc{i:05d}"
    return out

def words(s): return contamination.words(s)

def phrase_in(w, ph):
    p = words(ph) if isinstance(ph, str) else ph
    return any(w[i:i + len(p)] == p for i in range(len(w) - len(p) + 1))

def eval_texts():
    """Raw and expected text of the hard and spike cases, read only to check we do not reuse their wording."""
    out = []
    for p in ("training/eval/hard_cases.json", "crates/core/tests/fixtures/spike_cases.json"):
        for c in json.load(open(os.path.join(REPO, p))):
            out += [c["raw"], c.get("expected", "")]
    return [t for t in out if t]

def selftest():
    rows = generate(700, 21)
    assert rows == generate(700, 21) and rows != generate(700, 22)
    assert len(rows) == 700 and len({r["id"] for r in rows}) == 700 and len({r["target_roman"] for r in rows}) == 700
    pos, neg = [r for r in rows if r["sc"] == "pos"], [r for r in rows if r["sc"] == "neg"]
    assert abs(len(neg) / 700 - 0.25) < 0.02, len(neg)
    for lang, share in LANGS:
        assert abs(sum(r["lang"] == lang for r in rows) / 700 - share / 100) < 0.01, lang
    assert len(FRAMES) >= 40 and len({f[2] for f in FRAMES}) == len(FRAMES)
    assert len({k for r in pos for k in [(r["topic"])]}) >= 40
    markers = [words(m) for m in MARK_EN + MARK_HI]
    KEYWORDS = {"actually", "no", "wait", "sorry", "mean", "scratch", "make", "rather", "matlab", "ruko", "nahi"}
    seen_keys = set()
    for r in rows:
        assert r["kind"] == "self-correction" and r["lang"] in ("en", "hinglish", "en-in")
        g, raw = r["target_roman"], r["raw_roman"]
        assert not re.search("[\u0900-\u097f\u2013\u2014]|--| - ", g + raw) and raw == raw.lower() and not re.search(r"[.,?!;]", raw)
        assert (g[0].isupper() or g[0].isdigit()) and g[-1] in ".?!" and "  " not in g + raw
        gw, rw = words(g), words(raw)
        k = contamination.key(g); assert k not in seen_keys; seen_keys.add(k)
        if r["sc"] == "pos":
            assert phrase_in(rw, r["marker"]), (raw, r["marker"])
            assert not any(phrase_in(gw, m) for m in markers), g  # no marker word in the gold
            assert len(rw) > len(gw)
        else:
            assert gw == rw, (g, raw)  # every word kept
            assert set(gw) & KEYWORDS, g  # it does use a marker word
    # slot pairs: same frame never repeats the same (old, new)
    pairs = [(r["topic"], r["marker"], r["raw_roman"]) for r in pos]
    assert len(set(pairs)) == len(pairs)
    # hard and spike case wording absent: no shared 4 word run with any row (raw or gold), and no case text inside a row
    ev = eval_texts()
    def runs(t, n):
        w = words(t); return {tuple(w[i:i + n]) for i in range(len(w) - n + 1)}
    for n, field in ((4, "target_roman"), (5, "raw_roman")):  # a marker plus a shared number can repeat 4 words, so raw gets 5
        ev_n = set().union(*(runs(t, n) for t in ev))
        for r in rows:
            hit = runs(r[field], n) & ev_n
            assert not hit, (r[field], hit)
    # 8-gram overlap with every eval set (the pipeline's own check), counts only
    ref = contamination.eval_grams()[0]
    over = sum(bool(contamination.grams(r["target_roman"]) & ref) + bool(contamination.grams(r["raw_roman"]) & ref) for r in rows)
    assert over == 0, over
    print(f"selfcorrect selftest ok ({len(pos)} positive, {len(neg)} negative, {len(FRAMES)} frames, eval overlap {over})")

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=700); ap.add_argument("--seed", type=int, default=21)
    ap.add_argument("--out", default="training/data/selfcorrect.jsonl"); ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args()
    if a.selftest: return selftest()
    rows = generate(a.n, a.seed)
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    with open(a.out, "w") as f:
        for r in rows: f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"wrote {len(rows)} to {a.out}")

if __name__ == "__main__":
    main()
