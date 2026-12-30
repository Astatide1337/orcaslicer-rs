"""ramming.py SEED COUNT: the ramming editor against the function bodies of RammingChart.cpp and WipeTowerDialog.cpp.

The bodies are compiled with small stand-ins for the wx points and rectangles; painting and widgets are left out."""
from pathlib import Path
import os, random, re, subprocess, sys, tempfile

seed, count = map(int, sys.argv[1:])
gui = Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI'
source, header, dialog = [(gui / n).read_text() for n in ('RammingChart.cpp', 'RammingChart.hpp', 'WipeTowerDialog.cpp')]


def body(text, start):
    i = text.index(start)
    j, depth = text.index('{', i), 0
    for k in range(j, len(text)):
        depth += {'{': 1, '}': -1}.get(text[k], 0)
        if depth == 0:
            return text[i:k + 1]


cls = body(header, 'class Chart : public wxWindow') + ';'
cls = cls.replace('DECLARE_EVENT_TABLE()', '').replace('private:', 'public:')
constructor = body(dialog, 'RammingPanel::RammingPanel')
parse = constructor[constructor.index('std::stringstream stream'):constructor.index('m_chart = new Chart')]
text = body(dialog, 'std::string RammingPanel::get_parameters()')
functions = '\n'.join(body(source, s) for s in (
    'void Chart::mouse_clicked', 'void Chart::mouse_moved', 'void Chart::recalculate_line',
    'std::vector<float> Chart::get_ramming_speed', 'std::vector<std::pair<float,float>> Chart::get_buttons'))
program = r'''
#include <algorithm>
#include <cmath>
#include <iostream>
#include <sstream>
#include <vector>
struct wxPoint { int x = 0, y = 0; wxPoint() {} wxPoint(int a, int b) : x(a), y(b) {}
  wxPoint &operator+=(const wxPoint &o) { x += o.x; y += o.y; return *this; }
  wxPoint operator-(const wxPoint &o) const { return {x - o.x, y - o.y}; } };
struct wxSize { int x, y; wxSize(int a, int b) : x(a), y(b) {} wxSize operator-(const wxSize &o) const { return {x - o.x, y - o.y}; } };
struct wxPoint2DDouble { double m_x = 0, m_y = 0; wxPoint2DDouble() {} wxPoint2DDouble(double a, double b) : m_x(a), m_y(b) {}
  wxPoint2DDouble(const wxPoint &p) : m_x(p.x), m_y(p.y) {}
  wxPoint2DDouble &operator-=(const wxPoint2DDouble &o) { m_x -= o.m_x; m_y -= o.m_y; return *this; }
  wxPoint2DDouble operator+(const wxPoint2DDouble &o) const { return {m_x + o.m_x, m_y + o.m_y}; } };
struct wxRect { int x = 0, y = 0, width = 0, height = 0; wxRect() {}
  wxRect(int a, int b, int c, int d) : x(a), y(b), width(c), height(d) {}
  wxRect(wxPoint p, wxSize s) : x(p.x), y(p.y), width(s.x), height(s.y) {}
  int GetLeft() const { return x; } int GetTop() const { return y; } int GetRight() const { return x + width - 1; }
  int GetBottom() const { return y + height - 1; } int GetWidth() const { return width; } int GetHeight() const { return height; }
  wxPoint GetLeftBottom() const { return {x, GetBottom()}; } wxPoint GetTopLeft() const { return {x, y}; } wxSize GetSize() const { return {width, height}; }
  void Deflate(int d) { x += d; y += d; width -= 2 * d; height -= 2 * d; }
  bool Contains(wxPoint p) const { return p.x >= x && p.y >= y && p.x - x < width && p.y - y < height; } };
struct wxRect2DDouble { double m_x = 0, m_y = 0, m_width = 0, m_height = 0; wxRect2DDouble() {}
  wxRect2DDouble(double a, double b, double c, double d) : m_x(a), m_y(b), m_width(c), m_height(d) {}
  void SetRight(double v) { m_width = v - m_x; } void SetBottom(double v) { m_height = v - m_y; }
  wxPoint2DDouble GetLeftTop() const { return {m_x, m_y}; } };
enum { wxMOD_CONTROL = 2, wxID_ANY, wxBG_STYLE_PAINT, wxCURSOR_SIZENS, EVT_WIPE_TOWER_CHART_CHANGED };
struct wxMouseEvent { wxPoint at; int keys = 0; wxPoint GetPosition() const { return at; } int GetModifiers() const { return keys; } bool Dragging() const { return true; } };
struct wxPaintEvent {}; struct wxColour {}; static wxColour white, *wxWHITE = &white;
struct wxCursor { wxCursor(int = 0) {} }; static wxCursor wxNullCursor; struct wxCommandEvent { wxCommandEvent(int) {} };
struct wxWindow { wxWindow(wxWindow *, int, wxPoint, wxSize) {} void SetBackgroundColour(wxColour) {} void SetBackgroundStyle(int) {}
  void SetCursor(const wxCursor &) {} void Refresh() {} wxWindow *GetParent() { return nullptr; } };
static void wxPostEvent(wxWindow *, const wxCommandEvent &) {}
CLASS
void Chart::mouse_right_button_clicked(wxMouseEvent &) {} void Chart::mouse_double_clicked(wxMouseEvent &) {} void Chart::draw() {}
FUNCTIONS
static int scale(int v) { return v; }
struct RammingPanel { float m_ramming_line_width_multiplicator = 0, m_ramming_step_multiplicator = 0; Chart *m_chart;
  std::string get_parameters();
  RammingPanel(const std::string &parameters) { PARSE
    m_chart = new Chart(nullptr, wxRect(scale(10),scale(10),scale(480),scale(360)), buttons, ramming_speed_size, 0.25f, scale(10)); }
  ~RammingPanel() { delete m_chart; } };
TEXT
int main() {
  for (std::string line; std::getline(std::cin, line);) {
    std::stringstream parts(line); std::string part; std::getline(parts, part, '\t');
    RammingPanel p(part); Chart &c = *p.m_chart;
    std::cout << p.get_parameters() << ' ' << int(c.get_volume()) << " [";
    for (size_t i = 0; i < c.m_line_to_draw.size(); ++i) std::cout << (i ? ", " : "") << c.m_line_to_draw[i];
    std::cout << "]\n";
    while (std::getline(parts, part, '\t')) {
      std::stringstream in(part.substr(1)); int a = 0, b = 0, k = 0; in >> a >> b >> k; wxMouseEvent e; e.at = {a, b}; e.keys = k ? wxMOD_CONTROL : 0;
      switch (part[0]) { case 't': c.set_xy_range(a * 0.001, -1); break; case 'p': c.mouse_clicked(e); break;
        case 'd': c.mouse_moved(e); break; default: c.mouse_released(e); }
      std::cout << p.get_parameters() << ' ' << int(c.get_volume()) << ' ' << int(c.get_time() * 1000) << '\n';
    }
  }
}'''
for key, value in (('CLASS', cls), ('FUNCTIONS', functions), ('PARSE', parse), ('TEXT', text)):
    program = program.replace(key, value, 1)

rng = random.Random(seed)
rows = []
for _ in range(count):
    n = rng.choice([4, 10, 12, rng.randrange(1, 21)])
    speeds = [f'{rng.uniform(0, 60):.6g}' for _ in range(n)]
    # The original reads outside of its curve when less than two points are visible.
    points = [[0.05, rng.uniform(0, 60)], [0.05 + 0.02 * n, rng.uniform(0, 60)]]
    x = points[1][0]
    for _ in range(rng.randrange(6)):
        x += rng.choice([0.0005, 0.25, 0.45, rng.uniform(0.01, 1)])
        points.append([x, rng.uniform(-3, 64)])
    row = [f'{rng.randrange(10, 301)} {rng.choice([100, 120, 87.5])} ' + ' '.join(speeds) + '|' + ''.join(
        f' {a:.6g} {b:.6g}' for a, b in points)]
    time = n * 250
    for _ in range(rng.randrange(8)):
        if rng.random() < .3:
            time = max(1000, min(5000, time + rng.choice([-250, 250, 100])))
            row.append(f't{time}')
            time = time // 250 * 250
            continue
        a, b = rng.choice(points)
        px, py = 50 + int(a * 430 / (time / 1000)), 309 - int(b * 310 / 60)
        px, py = px + rng.randint(-6, 6), py + rng.randint(-6, 6)
        row.append(f'p{px} {py} {rng.randrange(2)}')
        for _ in range(rng.randrange(1, 5)):
            py += rng.randint(-60, 60)
            row.append(f'd{px + rng.randint(-9, 9)} {py}')
        if rng.random() < .8:
            row.append('r')
    rows.append('\t'.join(row))
data = '\n'.join(rows) + '\n'
with tempfile.TemporaryDirectory() as temp:
    (Path(temp) / 'main.cpp').write_text(program)
    subprocess.run(['g++', '-std=c++17', '-O1', '-fsanitize=address,undefined', '-fno-sanitize-recover=all', '-ffp-contract=off', 'main.cpp', '-o', 'main'], cwd=temp, check=True)
    want = subprocess.run([f'{temp}/main'], input=data, text=True, stdout=subprocess.PIPE, check=True).stdout.splitlines()
rust = Path(os.environ.get('CARGO_TARGET_DIR', 'target')) / 'release/examples/ramming'
got = subprocess.run([rust], input=data, text=True, stdout=subprocess.PIPE, check=True).stdout.splitlines()
i = 0
for row in rows:
    for step in row.split('\t'):
        if want[i] != got[i]:
            sys.exit(f'{row}\nat {step}\nC++  {want[i]}\nRust {got[i]}')
        i += 1
assert i == len(want) == len(got)
moved = sum(w != v for w, v in zip(want, want[1:]))
print(f'seed {seed}: {len(rows)} editors with {i} states identical ({moved} changes)')
