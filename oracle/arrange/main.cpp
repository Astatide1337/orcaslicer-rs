#include <iostream>
#include <sstream>
#include <cstring>
#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "Model.hpp"
#include "Arrange.hpp"
#include "Orient.hpp"
using namespace Slic3r;
using namespace arrangement;
using namespace std;
int main() {
    string line;
    while (getline(cin, line)) {
        istringstream in(line);
        ostringstream out;
        auto bits = [&](double v) {
            uint64_t b;
            memcpy(&b, &v, 8);
            out << " " << hex << b << dec;
        };
        char kind;
        int par;
        in >> kind >> par;
        auto progress = [&](unsigned n, string s) { out << " p" << n << s; };
        if (kind == 'O') {
            orientation::OrientMeshs m(1);
            indexed_triangle_set its;
            int nv, nf;
            in >> nv >> nf;
            its.vertices.resize(nv);
            its.indices.resize(nf);
            for (auto &v : its.vertices)
                in >> v.x() >> v.y() >> v.z();
            for (auto &f : its.indices)
                in >> f.x() >> f.y() >> f.z();
            m[0].mesh = TriangleMesh(move(its));
            orientation::OrientParams p;
            p.parallel = par;
            p.progressind = progress;
            orientation::orient(m, {}, p);
            auto &a = m[0];
            for (auto v : {a.orientation, a.axis, a.euler_angles})
                for (int i = 0; i < 3; i++)
                    bits(v[i]);
            bits(a.angle);
            for (int i = 0; i < 9; i++)
                bits(a.rotation_matrix.data()[i]);
        } else {
            ArrangeParams p;
            p.parallel = par;
            p.progressind = progress;
            auto emit = [&](const ArrangePolygon &a) {
                out << " a" << a.itemid << " " << a.bed_idx << " " << a.translation.x() << " "
                    << a.translation.y();
                bits(a.rotation);
            };
            p.on_packed = [&](const ArrangePolygon &a) {
                emit(a);
                out << " pr" << a.priority;
            };
            int n, k;
            coord_t w, h;
            in >> p.allow_rotations >> w >> h >> n >> k;
            bool exclusion = k < 0;
            ArrangePolygons a(n), b(abs(k));
            for (auto list : {&a, &b})
                for (auto &x : *list) {
                    int count;
                    in >> x.priority >> x.inflation >> x.translation.x() >> x.translation.y() >> count;
                    x.poly.contour.points.resize(count);
                    for (auto &v : x.poly.contour.points)
                        in >> v.x() >> v.y();
                    x.bed_idx = 0;
                    x.extrude_ids = {1};
                    if (list == &b) {
                        x.is_bed_exclusion = exclusion;
                        x.is_virt_object = true;
                    }
                }
            if (kind == 'B')
                arrange(a, b, BoundingBox({0, 0}, {w, h}), p);
            if (kind == 'C')
                arrange(a, b, CircleBed({w / 2, h / 2}, w / 2), p);
            if (kind == 'I')
                arrange(a, b, InfiniteBed(), p);
            if (kind == 'P')
                arrange(a, b, Polygon(Points{{0, 0}, {w, 0}, {w, h / 2}, {w / 2, h}, {0, h}}), p);
            out << " |";
            for (auto &x : a)
                emit(x);
        }
        cout << "RESULT" << out.str() << endl;
    }
}
