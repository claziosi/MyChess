#!/usr/bin/env python3
"""Generates the opponents' illustrated portraits (assets/avatars/*.svg).

All drawings are original, made of simple shapes, so they can be shipped
with the app under the project's own license. Run: python3 tools/avatars.py
"""
import os

OUT = os.path.join(os.path.dirname(__file__), "..", "assets", "avatars")


def shade(hexcol, k):
    """Darkens (k < 1) or lightens (k > 1) a #rrggbb color."""
    r, g, b = (int(hexcol[i:i + 2], 16) for i in (1, 3, 5))
    if k < 1:
        r, g, b = (int(c * k) for c in (r, g, b))
    else:
        r, g, b = (int(c + (255 - c) * (k - 1)) for c in (r, g, b))
    return f"#{r:02x}{g:02x}{b:02x}"


def portrait(p):
    skin = p["skin"]
    skin_d = shade(skin, 0.86)
    hair = p.get("hair_color", "#3b2a20")
    hair_d = shade(hair, 0.8)
    shirt = p["shirt"]
    bg = p["bg"]
    s = []
    a = s.append
    a('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" width="200" height="200">')
    a('<defs><clipPath id="c"><circle cx="100" cy="100" r="100"/></clipPath>'
      f'<radialGradient id="bg" cx="0.35" cy="0.3" r="0.9"><stop offset="0" stop-color="{shade(bg, 1.25)}"/>'
      f'<stop offset="1" stop-color="{shade(bg, 0.8)}"/></radialGradient></defs>')
    a('<g clip-path="url(#c)">')
    a('<rect width="200" height="200" fill="url(#bg)"/>')
    # Back hair (behind the head).
    hs = p.get("hair")
    if hs == "long":
        a(f'<path d="M52 95 Q50 40 100 38 Q150 40 148 95 L152 165 Q100 175 48 165 Z" fill="{hair_d}"/>')
    elif hs == "bun":
        a(f'<circle cx="100" cy="40" r="20" fill="{hair}"/><circle cx="100" cy="40" r="20" fill="none" stroke="{hair_d}" stroke-width="2"/>')
    elif hs == "curly":
        for (x, y, r) in [(58, 70, 18), (62, 100, 18), (66, 128, 16), (142, 70, 18), (138, 100, 18),
                          (134, 128, 16), (75, 48, 20), (100, 40, 22), (125, 48, 20)]:
            a(f'<circle cx="{x}" cy="{y}" r="{r}" fill="{hair}"/>')
    elif hs == "bob":
        a(f'<path d="M54 100 Q50 42 100 40 Q150 42 146 100 L146 128 Q130 132 128 118 L72 118 Q70 132 54 128 Z" fill="{hair}"/>')
    elif hs == "ponytail":
        a(f'<path d="M140 70 Q172 80 160 140 Q150 120 138 100 Z" fill="{hair}"/>')
    # Body and neck.
    a(f'<path d="M30 205 Q32 160 70 150 L130 150 Q168 160 170 205 Z" fill="{shirt}"/>')
    a(f'<path d="M30 205 Q32 160 70 150 L78 150 Q60 170 58 205 Z" fill="{shade(shirt, 0.85)}"/>')
    if p.get("robot"):
        a('<rect x="84" y="134" width="32" height="22" rx="4" fill="#6b7785"/>')
    else:
        a(f'<rect x="86" y="128" width="28" height="28" rx="8" fill="{skin_d}"/>')
    col = p.get("collar")
    if col == "coat":
        a('<path d="M70 150 L100 200 L130 150 L150 156 L160 205 L40 205 L50 156 Z" fill="#f4f6f8"/>'
          '<path d="M86 150 L100 178 L114 150" fill="none" stroke="#c9d3dc" stroke-width="2"/>')
    elif col == "turtleneck":
        a(f'<rect x="80" y="140" width="40" height="22" rx="9" fill="{shade(shirt, 1.15)}"/>')
    elif col == "hoodie":
        a(f'<path d="M64 152 Q100 185 136 152" fill="none" stroke="{shade(shirt, 0.75)}" stroke-width="6"/>'
          f'<line x1="92" y1="166" x2="90" y2="190" stroke="#ffffff" stroke-width="2.5"/>'
          f'<line x1="108" y1="166" x2="110" y2="190" stroke="#ffffff" stroke-width="2.5"/>')
    elif col == "cardigan":
        a(f'<path d="M84 152 L100 205 L116 152" fill="#fbeff2"/>'
          '<circle cx="104" cy="176" r="2.5" fill="#d9a9b6"/><circle cx="106" cy="192" r="2.5" fill="#d9a9b6"/>')
    elif col == "navy":
        a('<path d="M80 150 L100 172 L120 150" fill="#ffffff"/>'
          '<circle cx="84" cy="182" r="3" fill="#e2b84a"/><circle cx="116" cy="182" r="3" fill="#e2b84a"/>'
          '<circle cx="84" cy="196" r="3" fill="#e2b84a"/><circle cx="116" cy="196" r="3" fill="#e2b84a"/>')
    if p.get("necklace"):
        for i in range(9):
            x = 82 + i * 4.5
            y = 152 + (16 - (i - 4) ** 2)
            a(f'<circle cx="{x}" cy="{y}" r="2.6" fill="#fbf7ee" stroke="#d8cfbf" stroke-width="0.6"/>')
    if p.get("bowtie"):
        a('<path d="M100 152 L86 144 L86 160 Z M100 152 L114 144 L114 160 Z" fill="#b8323c"/>'
          '<circle cx="100" cy="152" r="3.5" fill="#8f2129"/>')
    # Ears and head.
    if not p.get("robot"):
        a(f'<ellipse cx="57" cy="98" rx="8" ry="11" fill="{skin_d}"/>')
        a(f'<ellipse cx="143" cy="98" rx="8" ry="11" fill="{skin_d}"/>')
        a(f'<ellipse cx="100" cy="92" rx="43" ry="50" fill="{skin}"/>')
        if p.get("earrings"):
            a('<circle cx="57" cy="113" r="4" fill="#e9c349"/><circle cx="143" cy="113" r="4" fill="#e9c349"/>')
    else:
        a('<rect x="56" y="44" width="88" height="96" rx="20" fill="#9aa6b2"/>'
          '<rect x="62" y="50" width="76" height="84" rx="16" fill="#c3ccd5"/>'
          '<rect x="68" y="76" width="64" height="26" rx="13" fill="#1d2430"/>'
          '<circle cx="86" cy="89" r="7" fill="#5ff0ff"/><circle cx="114" cy="89" r="7" fill="#5ff0ff"/>'
          '<circle cx="86" cy="89" r="12" fill="#5ff0ff" opacity="0.25"/><circle cx="114" cy="89" r="12" fill="#5ff0ff" opacity="0.25"/>'
          '<rect x="82" y="114" width="36" height="6" rx="3" fill="#6b7785"/>'
          '<line x1="100" y1="44" x2="100" y2="24" stroke="#9aa6b2" stroke-width="4"/>'
          '<circle cx="100" cy="21" r="6" fill="#ffcf4a"/>'
          '<rect x="46" y="80" width="10" height="22" rx="4" fill="#7d8894"/><rect x="144" y="80" width="10" height="22" rx="4" fill="#7d8894"/>')
        a('</g></svg>')
        return "\n".join(s)
    # Cheeks / freckles / wrinkles.
    a(f'<ellipse cx="76" cy="110" rx="8" ry="5" fill="#e8838a" opacity="{p.get("blush", 0.25)}"/>')
    a(f'<ellipse cx="124" cy="110" rx="8" ry="5" fill="#e8838a" opacity="{p.get("blush", 0.25)}"/>')
    if p.get("freckles"):
        for (x, y) in [(72, 104), (78, 108), (70, 110), (122, 108), (128, 104), (130, 110)]:
            a(f'<circle cx="{x}" cy="{y}" r="1.6" fill="#b5653f" opacity="0.7"/>')
    if p.get("wrinkles"):
        a(f'<path d="M66 96 Q70 101 68 106 M134 96 Q130 101 132 106" stroke="{skin_d}" stroke-width="2" fill="none"/>'
          f'<path d="M84 62 Q100 58 116 62" stroke="{skin_d}" stroke-width="2" fill="none"/>')
    # Front hair.
    if hs in ("short", "bun", "long", "ponytail", "curly"):
        a(f'<path d="M57 88 Q56 44 100 42 Q146 44 143 88 Q132 62 110 60 Q92 70 70 66 Q60 74 57 88 Z" fill="{hair}"/>')
    elif hs == "spiky":
        a(f'<path d="M56 86 L54 58 L66 64 L68 40 L82 54 L92 32 L102 50 L116 32 L120 54 L136 42 L134 64 L148 60 L144 88 Q130 66 100 64 Q72 66 56 86 Z" fill="{hair}"/>')
    elif hs == "bob":
        a(f'<path d="M56 92 Q56 44 100 42 Q144 44 144 92 Q140 70 128 66 L72 66 Q60 70 56 92 Z" fill="{hair}"/>')
    elif hs == "bald":
        a(f'<path d="M56 100 Q54 76 64 70 Q62 90 66 104 Z M144 100 Q146 76 136 70 Q138 90 134 104 Z" fill="{hair}"/>'
          f'<ellipse cx="88" cy="56" rx="12" ry="6" fill="#ffffff" opacity="0.25"/>')
    elif hs == "slick":
        a(f'<path d="M57 86 Q54 42 100 40 Q148 42 143 86 Q140 60 120 56 Q90 50 72 60 Q60 68 57 86 Z" fill="{hair}"/>'
          f'<path d="M78 52 Q100 46 128 58" stroke="{shade(hair, 1.4)}" stroke-width="2" fill="none"/>')
    # Eyebrows.
    bw = p.get("brow_w", 3)
    by = 76
    a(f'<path d="M74 {by + 2} Q84 {by - 4} 93 {by + 1}" stroke="{p.get("brow_color", hair_d)}" stroke-width="{bw}" fill="none" stroke-linecap="round"/>')
    tilt = p.get("brow_tilt", 0)
    a(f'<path d="M107 {by + 1 + tilt} Q116 {by - 4} 126 {by + 2}" stroke="{p.get("brow_color", hair_d)}" stroke-width="{bw}" fill="none" stroke-linecap="round"/>')
    # Eyes.
    if p.get("eyes") == "closed":
        a('<path d="M78 92 Q84 97 90 92 M110 92 Q116 97 122 92" stroke="#2b1d14" stroke-width="3" fill="none" stroke-linecap="round"/>')
    else:
        r = p.get("eye_r", 5)
        a(f'<ellipse cx="84" cy="91" rx="{r + 3}" ry="{r + 2}" fill="#ffffff"/><ellipse cx="116" cy="91" rx="{r + 3}" ry="{r + 2}" fill="#ffffff"/>')
        ec = p.get("eye_color", "#3a2618")
        a(f'<circle cx="85" cy="92" r="{r}" fill="{ec}"/><circle cx="117" cy="92" r="{r}" fill="{ec}"/>')
        a(f'<circle cx="85" cy="92" r="{r * 0.5}" fill="#120c08"/><circle cx="117" cy="92" r="{r * 0.5}" fill="#120c08"/>')
        a('<circle cx="87" cy="89.5" r="1.7" fill="#ffffff"/><circle cx="119" cy="89.5" r="1.7" fill="#ffffff"/>')
        if p.get("wink"):
            a(f'<ellipse cx="116" cy="91" rx="{r + 4}" ry="{r + 3}" fill="{skin}"/>'
              '<path d="M109 93 Q116 87 123 93" stroke="#2b1d14" stroke-width="3" fill="none" stroke-linecap="round"/>')
    # Glasses.
    g = p.get("glasses")
    if g == "round":
        a('<g fill="none" stroke="#6b4f3a" stroke-width="2.5"><circle cx="84" cy="91" r="12"/><circle cx="116" cy="91" r="12"/>'
          '<path d="M96 90 Q100 87 104 90"/><path d="M72 89 L58 86 M128 89 L142 86"/></g>')
    elif g == "square":
        a('<g fill="#ffffff" fill-opacity="0.12" stroke="#22303c" stroke-width="3"><rect x="70" y="81" width="27" height="20" rx="4"/><rect x="103" y="81" width="27" height="20" rx="4"/>'
          '<path d="M97 89 L103 89" /><path d="M70 87 L58 85 M130 87 L142 85" fill="none"/></g>')
    elif g == "half":
        a('<g fill="none" stroke="#7a1f2b" stroke-width="3"><path d="M71 92 Q84 104 97 92"/><path d="M103 92 Q116 104 129 92"/>'
          '<path d="M71 90 L97 90 M103 90 L129 90 M97 90 Q100 88 103 90"/></g>')
    # Nose.
    a(f'<path d="M100 96 Q95 110 99 113 Q102 114 104 112" stroke="{skin_d}" stroke-width="2.5" fill="none" stroke-linecap="round"/>')
    # Facial hair.
    fh = p.get("facial")
    if fh == "beard":
        fc = p.get("facial_color", hair)
        a(f'<path d="M58 100 Q60 150 100 152 Q140 150 142 100 Q134 120 118 118 Q100 112 82 118 Q66 120 58 100 Z" fill="{fc}"/>')
        a(f'<path d="M82 119 Q100 110 118 119 Q112 124 100 122 Q88 124 82 119 Z" fill="{shade(fc, 0.9)}"/>')
    elif fh == "mustache":
        a(f'<path d="M80 121 Q90 112 100 118 Q110 112 120 121 Q110 119 100 122 Q90 119 80 121 Z" fill="{p.get("facial_color", hair)}"/>')
    # Mouth.
    m = p.get("mouth", "smile")
    if m == "grin":
        a('<path d="M84 124 Q100 142 116 124 Z" fill="#7b2a2a"/><path d="M87 125 L113 125 L111 129 L89 129 Z" fill="#ffffff"/>')
    elif m == "smirk":
        a('<path d="M88 128 Q102 132 114 123" stroke="#7b2a2a" stroke-width="3" fill="none" stroke-linecap="round"/>')
    elif m == "calm":
        a('<path d="M90 128 Q100 131 110 128" stroke="#7b2a2a" stroke-width="3" fill="none" stroke-linecap="round"/>')
    elif m == "lipstick":
        a('<path d="M86 126 Q100 138 114 126 Q100 130 86 126 Z" fill="#c2344a"/>')
    else:
        a('<path d="M86 125 Q100 137 114 125" stroke="#7b2a2a" stroke-width="3" fill="none" stroke-linecap="round"/>')
    # Hats.
    hat = p.get("hat")
    if hat == "cap":
        hc = p.get("hat_color", "#d9483b")
        a(f'<path d="M56 74 Q58 36 100 34 Q142 36 144 74 Q100 62 56 74 Z" fill="{hc}"/>'
          f'<path d="M138 70 Q166 70 176 78 Q156 82 136 76 Z" fill="{shade(hc, 0.8)}"/>'
          f'<circle cx="100" cy="36" r="4" fill="{shade(hc, 0.8)}"/>')
    elif hat == "captain":
        a('<path d="M52 64 Q100 46 148 64 L144 76 Q100 66 56 76 Z" fill="#1f2a44"/>'
          '<path d="M60 64 Q58 30 100 26 Q142 30 140 64 Q100 52 60 64 Z" fill="#fbfbf7"/>'
          '<path d="M60 60 Q100 48 140 60 L140 66 Q100 54 60 66 Z" fill="#1f2a44"/>'
          '<circle cx="100" cy="50" r="7" fill="#e2b84a"/><path d="M96 50 L104 50 M100 46 L100 54" stroke="#9c7a22" stroke-width="2"/>')
    elif hat == "bow":
        a('<path d="M120 44 L108 34 L108 54 Z M120 44 L132 34 L132 54 Z" fill="#e05a8a"/><circle cx="120" cy="44" r="4" fill="#b83a69"/>')
    if p.get("headphones"):
        a('<path d="M54 92 Q52 30 100 30 Q148 30 146 92" stroke="#2a2a2a" stroke-width="7" fill="none"/>'
          '<rect x="44" y="84" width="16" height="26" rx="6" fill="#2a2a2a"/><rect x="140" y="84" width="16" height="26" rx="6" fill="#2a2a2a"/>')
    a('</g></svg>')
    return "\n".join(s)


PEOPLE = {
    "leo": dict(bg="#f6c945", skin="#f3c9a6", hair="spiky", hair_color="#b0562a", shirt="#3f9b5a",
                freckles=True, mouth="grin", eye_r=5.5, blush=0.4),
    "josette": dict(bg="#b9a3d6", skin="#f2d0bc", hair="bun", hair_color="#c9c7c4", shirt="#e48aa0",
                    collar="cardigan", glasses="round", necklace=True, wrinkles=True, mouth="smile",
                    brow_color="#9b9995"),
    "kevin": dict(bg="#6fb7e8", skin="#e9b98f", hair="short", hair_color="#4a3223", shirt="#2f5d9e",
                  collar="hoodie", hat="cap", hat_color="#e0533e", mouth="smirk", headphones=False, wink=True),
    "sophie": dict(bg="#7cc7b2", skin="#f5d2b8", hair="long", hair_color="#6b3f24", shirt="#2a8c8c",
                   glasses="square", mouth="lipstick", earrings=False),
    "bertrand": dict(bg="#5f8fc6", skin="#e6b38f", hair="short", hair_color="#e9e6e1", shirt="#1f2a44",
                     collar="navy", hat="captain", facial="beard", facial_color="#f1efea",
                     wrinkles=True, mouth="smile", brow_color="#d9d6d0", brow_w=4),
    "ines": dict(bg="#e8735f", skin="#b97a55", hair="curly", hair_color="#22160f", shirt="#b8323c",
                 earrings=True, mouth="lipstick", eye_r=5.2),
    "hugo": dict(bg="#93c47d", skin="#f0c4a0", hair="slick", hair_color="#1d1a18", shirt="#d6dde4",
                 collar="coat", bowtie=True, facial="mustache", mouth="smile", brow_tilt=-2),
    "aiko": dict(bg="#c592e0", skin="#f6d7bd", hair="bob", hair_color="#141218", shirt="#6a3fb5",
                 collar="hoodie", hat="bow", mouth="grin", eye_r=5.5, blush=0.35),
    "volkov": dict(bg="#7d6a5a", skin="#e9c2a2", hair="bald", hair_color="#8a8580", shirt="#26262a",
                   collar="turtleneck", facial="beard", facial_color="#8f8a84", brow_w=5,
                   brow_tilt=-3, brow_color="#5a5652", mouth="calm", wrinkles=True, glasses="round"),
    "oracle": dict(bg="#24364f", skin="#000000", shirt="#3c4a5c", robot=True),
}


def main():
    os.makedirs(OUT, exist_ok=True)
    for name, p in PEOPLE.items():
        with open(os.path.join(OUT, f"{name}.svg"), "w") as f:
            f.write(portrait(p) + "\n")
    print(f"{len(PEOPLE)} portraits -> {os.path.normpath(OUT)}")


if __name__ == "__main__":
    main()
