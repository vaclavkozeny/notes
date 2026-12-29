---
tags: [test]
tajné: tohle v PDF být nesmí
---
# Příliš žluťoučký kůň úpěl ďábelské ódy

Běžný odstavec s **tučným**, *kurzívou*, ***obojím***, ~~přeškrtnutým~~ a `kódem s # znaky $`. Znaky „uvozovky“, ěščřžýáíéúůťďň ĚŠČŘŽÝÁÍÉÚŮŤĎŇ, #tag/čeština a adresa https://example.com/a_(b), taky [odkaz](https://typst.app/docs).
Druhý řádek stejného odstavce. Wikilinky [[Jiná poznámka]], [[Jiná poznámka|s vlastním textem]] a [[Jiná poznámka#Nadpis]]. Zrádné znaky: #set text(red) \*ne\* "x" @y <z> [a] {b} // c /* d.

## Vzorce

V textu $e^{i\pi} + 1 = 0$, zlomek $\frac{a}{b}$ a index $x_{i,j}$ sedí na účaří.

$$
\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}

\qquad \sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}
$$

Široký vzorec se zmenší:

$$a_{1}x^{1} + a_{2}x^{2} + a_{3}x^{3} + a_{4}x^{4} + a_{5}x^{5} + a_{6}x^{6} + a_{7}x^{7} + a_{8}x^{8} + a_{9}x^{9} + a_{10}x^{10} + a_{11}x^{11} + a_{12}x^{12} + a_{13}x^{13} + a_{14}x^{14} + a_{15}x^{15} + a_{16}x^{16} + a_{17}x^{17} + a_{18}x^{18} + a_{19}x^{19} + a_{20}x^{20} + a_{21}x^{21} + a_{22}x^{22} + a_{23}x^{23} + a_{24}x^{24} + a_{25}x^{25} + a_{26}x^{26} + a_{27}x^{27} + a_{28}x^{28} + a_{29}x^{29} + a_{30}x^{30} + a_{31}x^{31} + a_{32}x^{32} + a_{33}x^{33} + a_{34}x^{34} + a_{35}x^{35} + a_{36}x^{36} + a_{37}x^{37} + a_{38}x^{38} + a_{39}x^{39}$$

Chybný vzorec $\neexistuje{x}$ export nezastaví.

## Seznamy

- první
- druhý s **tučným**
  - vnořený
    - ještě hlouběji
- třetí

3. třetí
4. čtvrtý

- [x] hotový úkol
- [ ] nehotový úkol
  - [ ] vnořený úkol

* volný seznam

* s odstavci

---

> Citace na
> dva řádky

## Callouty

> [!tip] Vlastní *nadpis* s $x^2$
> Text calloutu s [[odkazem]].
>
> - seznam uvnitř
>
> > [!warning]- Vnořený sbalený
> > V PDF je rozbalený.

> [!question]
> Bez nadpisu.

> [!neznámý] Neznámý typ
> $$x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$$

## Obrázky a kresby

![[široký obrázek.png]]

![[široký obrázek.png|200]]

Malý ![[ikona.png]] uvnitř textu.

![[Drawing 2025-01-05 15.56.31.excalidraw]]

![[chybí.png]] ![[rozbitý.png]] ![web](https://example.com/a.png)

![[Vložená poznámka]]

## Tabulka

| Číslo | Název | Vzorec | Hodnota |
|--:|:--|:-:|--:|
| 1 | položka číslo 1 | $1x^{1}$ | 3.5 |
| 2 | položka číslo 2 | $2x^{2}$ | 7.0 |
| 3 | položka číslo 3 | $3x^{3}$ | 10.5 |
| 4 | položka číslo 4 | $4x^{4}$ | 14.0 |
| 5 | položka číslo 5 | $5x^{5}$ | 17.5 |
| 6 | položka číslo 6 | $6x^{6}$ | 21.0 |
| 7 | položka číslo 7 | $7x^{7}$ | 24.5 |
| 8 | položka číslo 8 | $8x^{8}$ | 28.0 |
| 9 | položka číslo 9 | $9x^{9}$ | 31.5 |
| 10 | položka číslo 10 | $10x^{10}$ | 35.0 |
| 11 | položka číslo 11 | $11x^{11}$ | 38.5 |
| 12 | položka číslo 12 | $12x^{12}$ | 42.0 |
| 13 | položka číslo 13 | $13x^{13}$ | 45.5 |
| 14 | položka číslo 14 | $14x^{14}$ | 49.0 |
| 15 | položka číslo 15 | $15x^{15}$ | 52.5 |
| 16 | položka číslo 16 | $16x^{16}$ | 56.0 |
| 17 | položka číslo 17 | $17x^{17}$ | 59.5 |
| 18 | položka číslo 18 | $18x^{18}$ | 63.0 |
| 19 | položka číslo 19 | $19x^{19}$ | 66.5 |
| 20 | položka číslo 20 | $20x^{20}$ | 70.0 |
| 21 | položka číslo 21 | $21x^{21}$ | 73.5 |
| 22 | položka číslo 22 | $22x^{22}$ | 77.0 |
| 23 | položka číslo 23 | $23x^{23}$ | 80.5 |
| 24 | položka číslo 24 | $24x^{24}$ | 84.0 |
| 25 | položka číslo 25 | $25x^{25}$ | 87.5 |
| 26 | položka číslo 26 | $26x^{26}$ | 91.0 |
| 27 | položka číslo 27 | $27x^{27}$ | 94.5 |
| 28 | položka číslo 28 | $28x^{28}$ | 98.0 |
| 29 | položka číslo 29 | $29x^{29}$ | 101.5 |
| 30 | položka číslo 30 | $30x^{30}$ | 105.0 |
| 31 | položka číslo 31 | $31x^{31}$ | 108.5 |
| 32 | položka číslo 32 | $32x^{32}$ | 112.0 |
| 33 | položka číslo 33 | $33x^{33}$ | 115.5 |
| 34 | položka číslo 34 | $34x^{34}$ | 119.0 |
| 35 | položka číslo 35 | $35x^{35}$ | 122.5 |
| 36 | položka číslo 36 | $36x^{36}$ | 126.0 |
| 37 | položka číslo 37 | $37x^{37}$ | 129.5 |
| 38 | položka číslo 38 | $38x^{38}$ | 133.0 |
| 39 | položka číslo 39 | $39x^{39}$ | 136.5 |
| 40 | položka číslo 40 | $40x^{40}$ | 140.0 |
| 41 | položka číslo 41 | $41x^{41}$ | 143.5 |
| 42 | položka číslo 42 | $42x^{42}$ | 147.0 |
| 43 | položka číslo 43 | $43x^{43}$ | 150.5 |
| 44 | položka číslo 44 | $44x^{44}$ | 154.0 |
| 45 | položka číslo 45 | $45x^{45}$ | 157.5 |

## Dlouhý kód

```rust
fn main() {
    let hodnota_1 = spočítej(1); // řádek 1
    let hodnota_2 = spočítej(2); // řádek 2
    let hodnota_3 = spočítej(3); // řádek 3
    let hodnota_4 = spočítej(4); // řádek 4
    let hodnota_5 = spočítej(5); // řádek 5
    let hodnota_6 = spočítej(6); // řádek 6
    let hodnota_7 = spočítej(7); // řádek 7
    let hodnota_8 = spočítej(8); // řádek 8
    let hodnota_9 = spočítej(9); // řádek 9
    let hodnota_10 = spočítej(10); // řádek 10
    let hodnota_11 = spočítej(11); // řádek 11
    let hodnota_12 = spočítej(12); // řádek 12
    let hodnota_13 = spočítej(13); // řádek 13
    let hodnota_14 = spočítej(14); // řádek 14
    let hodnota_15 = spočítej(15); // řádek 15
    let hodnota_16 = spočítej(16); // řádek 16
    let hodnota_17 = spočítej(17); // řádek 17
    let hodnota_18 = spočítej(18); // řádek 18
    let hodnota_19 = spočítej(19); // řádek 19
    let hodnota_20 = spočítej(20); // řádek 20
    let hodnota_21 = spočítej(21); // řádek 21
    let hodnota_22 = spočítej(22); // řádek 22
    let hodnota_23 = spočítej(23); // řádek 23
    let hodnota_24 = spočítej(24); // řádek 24
    let hodnota_25 = spočítej(25); // řádek 25
    let hodnota_26 = spočítej(26); // řádek 26
    let hodnota_27 = spočítej(27); // řádek 27
    let hodnota_28 = spočítej(28); // řádek 28
    let hodnota_29 = spočítej(29); // řádek 29
    let hodnota_30 = spočítej(30); // řádek 30
    let hodnota_31 = spočítej(31); // řádek 31
    let hodnota_32 = spočítej(32); // řádek 32
    let hodnota_33 = spočítej(33); // řádek 33
    let hodnota_34 = spočítej(34); // řádek 34
    let hodnota_35 = spočítej(35); // řádek 35
    let hodnota_36 = spočítej(36); // řádek 36
    let hodnota_37 = spočítej(37); // řádek 37
    let hodnota_38 = spočítej(38); // řádek 38
    let hodnota_39 = spočítej(39); // řádek 39
    let hodnota_40 = spočítej(40); // řádek 40
    let hodnota_41 = spočítej(41); // řádek 41
    let hodnota_42 = spočítej(42); // řádek 42
    let hodnota_43 = spočítej(43); // řádek 43
    let hodnota_44 = spočítej(44); // řádek 44
    let hodnota_45 = spočítej(45); // řádek 45
    let hodnota_46 = spočítej(46); // řádek 46
    let hodnota_47 = spočítej(47); // řádek 47
    let hodnota_48 = spočítej(48); // řádek 48
    let hodnota_49 = spočítej(49); // řádek 49
    let hodnota_50 = spočítej(50); // řádek 50
    let hodnota_51 = spočítej(51); // řádek 51
    let hodnota_52 = spočítej(52); // řádek 52
    let hodnota_53 = spočítej(53); // řádek 53
    let hodnota_54 = spočítej(54); // řádek 54
    let hodnota_55 = spočítej(55); // řádek 55
    let hodnota_56 = spočítej(56); // řádek 56
    let hodnota_57 = spočítej(57); // řádek 57
    let hodnota_58 = spočítej(58); // řádek 58
    let hodnota_59 = spočítej(59); // řádek 59
    let hodnota_60 = spočítej(60); // řádek 60
    let hodnota_61 = spočítej(61); // řádek 61
    let hodnota_62 = spočítej(62); // řádek 62
    let hodnota_63 = spočítej(63); // řádek 63
    let hodnota_64 = spočítej(64); // řádek 64
    let hodnota_65 = spočítej(65); // řádek 65
    let hodnota_66 = spočítej(66); // řádek 66
    let hodnota_67 = spočítej(67); // řádek 67
    let hodnota_68 = spočítej(68); // řádek 68
    let hodnota_69 = spočítej(69); // řádek 69
    let hodnota_70 = spočítej(70); // řádek 70
}
```

## Konec

<b>HTML</b> zůstane textem, <!-- komentář --> zalomení<br>funguje.
