"""Desenha o ícone do Pauta: um microfone de mesa cuja cabeça é um arroba.

Reuniões (o microfone) e e-mails (o arroba) num sinal só. Ideia do usuário, 15/12/2026.

Uso (na raiz do projeto, precisa do Pillow): python src-tauri/icons/gerar.py

Abaixo de 40 px o desenho é outro: o arroba cresce e se apoia direto na base, sem o suporte em U. Com
os dois, sobram anéis demais para poucos pixels e o ícone vira um borrão. No .ico, a entrada de
32 px vem primeiro porque é ela que o Tauri usa por padrão.
"""
import io
import math
import struct
from pathlib import Path

from PIL import Image, ImageDraw

AQUI = Path(__file__).parent
TOPO, BASE = (0x34, 0x49, 0x5E), (0x1B, 0x28, 0x36)
CONTORNO = (0x6C, 0x84, 0x9B)  # separa o bloco escuro da barra de tarefas escura
BRANCO = (255, 255, 255, 255)
ZOOM = 16  # desenha maior e reduz, para bordas suaves

# Medidas no lado do próprio desenho.
# bloco: margem, raio, contorno
# arroba: centro y, raio do anel, raio do miolo, traço
# suporte: centro y do arco, raio x, raio y, y das pontas, traço (só nos grandes)
# pe: y da base, meia largura, traço
DESENHOS = {
    16: dict(bloco=(0, 3.5, 0), arroba=(7, 5.25, 1.85, 1.4), suporte=None, pe=(14.5, 3, 1)),
    20: dict(bloco=(0, 4.5, 0), arroba=(8.7, 6.1, 2.2, 1.65), suporte=None, pe=(17.3, 3.6, 1.5)),
    24: dict(bloco=(0, 5.5, 0), arroba=(10.5, 7.5, 2.7, 2), suporte=None, pe=(21, 4, 2)),
    32: dict(bloco=(0, 7, 0), arroba=(13.9, 9.8, 3.6, 2.55), suporte=None, pe=(27.7, 5.7, 2.3)),
    64: dict(bloco=(2, 14, 1), arroba=(24.2, 14.9, 5.4, 3.9), suporte=(25.6, 21.4, 21.4, 25.2, 3), pe=(53.1, 8.4, 3)),
}


def arco(cx, cy, rx, ry, de, ate):
    """Pontos de um arco, em graus, com 0 à direita e 90 embaixo."""
    n = 96
    return [(cx + rx * math.cos(math.radians(de + (ate - de) * i / n)),
             cy + ry * math.sin(math.radians(de + (ate - de) * i / n))) for i in range(n + 1)]


def desenhar(lado: int) -> Image.Image:
    base = lado if lado in DESENHOS else 32 if lado < 40 else 64
    m = DESENHOS[base]
    e, px, cx = lado * ZOOM / base, lado * ZOOM, base / 2

    img = Image.new("RGBA", (px, px))
    d = ImageDraw.Draw(img)
    margem, raio, contorno = m["bloco"]
    degrade = Image.new("RGBA", (1, px))
    for y in range(px):
        t = y / (px - 1)
        degrade.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(TOPO, BASE)) + (255,))

    def bloco(recuo, cor):
        a, b = (margem + recuo) * e, (base - margem - recuo) * e - 1
        masc = Image.new("L", (px, px), 0)
        ImageDraw.Draw(masc).rounded_rectangle([a, a, b, b], max(0, raio - recuo) * e, fill=255)
        img.paste(cor, (0, 0), masc)

    bloco(0, Image.new("RGBA", (px, px), CONTORNO + (255,)))
    bloco(contorno, degrade.resize((px, px)))

    def traco(pontos, largura):
        r = largura * e / 2
        pts = [(x * e, y * e) for x, y in pontos]
        for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
            n = max(1, round(math.hypot(x1 - x0, y1 - y0)))
            for i in range(n + 1):
                x, y = x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n
                d.ellipse([x - r, y - r, x + r - 1, y + r - 1], fill=BRANCO)

    # Arroba: o miolo, a perna que sai dele pela direita e o anel que dá a volta por cima.
    cy, anel, miolo, k = m["arroba"]
    gancho = (anel - miolo) / 2
    desce = cy + miolo * 0.25
    traco(arco(cx + miolo + gancho, desce, gancho, gancho, 180, 0) + arco(cx, cy, anel, anel, 0, -308), k)
    traco(arco(cx, cy, miolo, miolo, 0, 360), k)
    traco([(cx + miolo, cy), (cx + miolo, desce)], k)

    # Suporte em U (só nos grandes), haste e base.
    fundo = cy + anel
    if m["suporte"]:
        sy, rx, ry, pontas, k = m["suporte"]
        traco([(cx + rx, pontas)] + arco(cx, sy, rx, ry, 0, 180) + [(cx - rx, pontas)], k)
        fundo = sy + ry
    by, meia, kp = m["pe"]
    traco([(cx, fundo), (cx, by)], k)
    traco([(cx - meia, by), (cx + meia, by)], kp)
    return img.resize((lado, lado), Image.Resampling.BOX)


def png(lado: int) -> bytes:
    b = io.BytesIO()
    desenhar(lado).save(b, "PNG", optimize=True)
    return b.getvalue()


def ico(lados: list[int]) -> bytes:
    dados = [png(n) for n in lados]
    saida, pos = struct.pack("<HHH", 0, 1, len(lados)), 6 + 16 * len(lados)
    for n, b in zip(lados, dados):
        saida += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(b), pos)
        pos += len(b)
    return saida + b"".join(dados)


if __name__ == "__main__":
    (AQUI / "32x32.png").write_bytes(png(32))
    (AQUI / "128x128.png").write_bytes(png(128))
    (AQUI / "128x128@2x.png").write_bytes(png(256))
    (AQUI / "icon.ico").write_bytes(ico([32, 16, 20, 24, 30, 36, 40, 48, 64, 256]))
    for lado in (16, 20, 24):
        (AQUI / f"bandeja-{lado}.png").write_bytes(png(lado))
