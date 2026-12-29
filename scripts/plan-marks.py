#!/usr/bin/env python3
"""Records query plans together with the right place of each step in its statement, to judge Lenz SQL's marks by.

The right places are not worked out from the plan: every statement is explained a second time with each place that names a
table naming a copy of its own (`orders__1`, `orders__2`). When both plans are the same but for those names, the second
says which place each step reads. Where the database plans the two differently, the statement is left out.

    plan-marks.py --postgres 'host=/tmp/pg port=5533 user=postgres' --duckdb plans.duckdb setup
    plan-marks.py … record crates/sql-core/src/golden/plans.sql crates/sql-core/src/golden/plans.json
    plan-marks.py --sqlite record crates/sql-core/src/golden/plans.sql crates/sql-core/src/golden/lite.json
    plan-marks.py … random <seed> <statements> random.json

`setup` creates its tables in the PostgreSQL database and the DuckDB file it is given: use an empty, throwaway one. `random`
makes statements up, with about 20,000 plans a minute. Judge a recording with

    LENZ_PLANS=random.json cargo test -p sql-core a_recording_has_no_wrong_mark -- --ignored

Needs `psql` and the `duckdb` program.
"""
import argparse
import itertools
import json
import random
import re
import sqlite3
import subprocess
from concurrent.futures import ThreadPoolExecutor

COPIES = 12
TABLES = {'customers': "select g::int id, 'c'||g as name, case when g%50=0 then 'GR' else 'DE' end country, (case when g%7=0 then null else g/7 end)::int parent_id from generate_series(1,20000) t(g)",
          'orders': "select g::int id, ((g*7919)%20000+1)::int customer_id, date '2025-01-01' + (g%700)::int created, (g%1000)::numeric(10,2) total, case when g%10=1 then 'a gift' else 'x' end note, (g%200+1)::int product_id from generate_series(1::bigint,300000::bigint) t(g)",
          'products': "select g::int id, 'p'||g as name, (g%9)::int category, (g*1.5)::numeric(10,2) price from generate_series(1,200) t(g)",
          'items': 'select g::int id, (g%300000+1)::int order_id, (g%200+1)::int product_id, (g%5+1)::int quantity from generate_series(1,400000) t(g)',
          '"Order Notes"': 'select id, note as "The Note" from orders where id%100=0',
          's2.orders': 'select * from orders where id < 50000'}
EVENTS = "select g::int id, date '2025-01-01' + (g%365)::int as at, 'k'||(g%5) kind from generate_series(1,50000) t(g)"
LITE = {'customers': 'id integer primary key, name text, country text, parent_id int', 'orders': 'id integer primary key, customer_id int, created text, total numeric, note text, product_id int', 'products': 'id integer primary key, name text, category int, price numeric',
        'items': 'id int, order_id int, product_id int, quantity int', '"Order Notes"': 'id int, "The Note" text', 's2.orders': 'id int, customer_id int, created text, total numeric, note text, product_id int', 'events': 'id int, at text, kind text'}
VIEWS = """create view gr as select * from customers where country='GR';
create view busy as select c.id, count(*) n from customers c join orders o on o.customer_id=c.id group by c.id having count(*)>14;"""
# What the reader reads; the rest of a plan is left out of the recording.
POSTGRES = set('Node Type,Plans,Subplan Name,Parent Relationship,Partial Mode,Strategy,Join Type,Relation Name,Schema,Alias,CTE Name,Function Name,Index Name,Index Cond,Recheck Cond,TID Cond,Filter,Output,Hash Cond,Merge Cond,Join Filter,Sort Key,Group Key,Actual Loops,Plan Rows,Actual Rows,Actual Total Time,Rows Removed by Filter,Rows Removed by Join Filter,Rows Removed by Index Recheck,Sort Space Type,Sort Space Used,Disk Usage,Hash Batches,Workers Launched,Workers Planned'.split(','))
DUCKDB = {'name', 'children', 'extra_info', 'intermediate_rows', 'rows_scanned', 'timing'}
SAID = set('Table,Type,Projections,Filters,Conditions,Join Type,Groups,Order By,Expression,Estimated Cardinality,CTE Name,Table Index,CTE Index,Function,Top'.split(','))


def copy(table, k): return f'{table[:-1]}__{k}"' if table.endswith('"') else f'{table}__{k}'


def setup():
    """The tables, and the copies that each place names in the second plan."""
    pg, duck = ['create schema s2;'], ['create schema s2;']
    for name, rows in TABLES.items():
        for table in [name] + [copy(name, k) for k in range(1, COPIES + 1)]:
            made = f'create table {table} as {rows};'
            pg.append(made); duck.append(made)
            if name in ('customers', 'orders', 'products'): pg.append(f'alter table {table} add primary key(id);')
            if name == 'orders': pg.append(f'create index on {table}(customer_id);'); duck.append(f'alter table {table} add primary key(id);')
            if name == 'items': pg.append(f'create index on {table}(order_id);')
    for end in [''] + [f'__{k}' for k in range(1, COPIES + 1)]:
        parts = ''.join(f"create table events_{p}{end} partition of events{end} for values from ('{a}') to ('{b}');" for p, a, b in (('a', '2025-01-01', '2025-07-01'), ('b', '2025-07-01', '2026-01-01')))
        pg.append(f'create table events{end}(id int, at date, kind text) partition by range(at); {parts} insert into events{end} {EVENTS};')
        duck.append(f'create table events{end} as {EVENTS};')
    postgres('\n'.join(pg) + VIEWS)
    # The copies must be planned alike: their statistics come from as many rows as there are.
    postgres("do $$ begin execute format('alter database %I set default_statistics_target=1000', current_database()); execute format('alter database %I set statement_timeout=''20s''', current_database()); end $$;")
    postgres('analyze;')
    duckdb('\n'.join(duck) + VIEWS, write=True)


def postgres(script):
    r = subprocess.run(['psql', ARGS.postgres, '-XqAt', '-v', 'ON_ERROR_STOP=0' if 'echo' in script else 'ON_ERROR_STOP=1'], input=script, capture_output=True, text=True)
    if r.returncode: raise SystemExit(r.stderr)
    return r.stdout


def duckdb(script, write=False):
    r = subprocess.run(['duckdb', *([] if write else ['-readonly']), '-list', '-noheader', ARGS.duckdb], input=script, capture_output=True, text=True)
    if write and r.returncode: raise SystemExit(r.stderr)
    return r.stdout


def sqlite():
    """The tables in SQLite, without rows: only the plans are asked for."""
    db = sqlite3.connect(':memory:')
    db.execute("attach ':memory:' as s2")
    for name, columns in LITE.items():
        for table in [name] + [copy(name, k) for k in range(1, COPIES + 1)]:
            db.execute(f'create table {table}({columns})')
            at = re.sub(r'\W', '_', table)
            if name == 'orders': db.execute(f'create index {at}_c on {table}(customer_id)')
            if name == 'items': db.execute(f'create index {at}_o on {table}(order_id, product_id)')
            if name == 'customers': db.execute(f'create index {at}_n on {table}(country)')
    db.executescript(VIEWS.replace('create view gr as select *', 'create view gr as select id, name, country, parent_id'))
    return db


# A read whose place the recording does not know: of a common table expression, of a query in FROM, or in a statement
# written by hand, whose places have no numbers.
UNKNOWN = 999999999


def lites(made):
    """What [`record`] records, of SQLite, whose plan names a table by its alias: `made` has an alias of its own at every
    place, which changes no plan."""
    db, out, left = sqlite(), [], []
    for name, marked in made:
        # SQLite's dates are texts.
        marked = re.sub(r"\bdate '", "'", marked)
        sql, _, at = forms(marked)
        twin = re.sub(r'§(\d+)', r'__\1', re.sub(r'\{((?:\w+\.)?)(\w+)§(\d+)\}', r'\1\2 as \2§\3', marked)).replace('{', '').replace('}', '')
        numbers = [m[1] for m in re.finditer(r'\{[^}]*§(\d+)\}', marked)]
        try: a, b = (db.execute('explain query plan ' + s).fetchall() for s in (sql, twin))
        except sqlite3.Error as e: left.append(f'sqlite refuses ({e}): {name}'); continue
        if a != [(*r[:3], re.sub(r'__\d+', '', r[3])) for r in b]: left.append(f'sqlite plans it in another way: {name}'); continue

        # The lines as the reader goes through them: each before those under it.
        def walk(up): return [r for row in b if row[1] == up for r in [row] + walk(row[0])]
        lines = [re.search(r'^\w+ (?:\w+?__(\d+)|(\S+))', r[3]) for r in walk(0) if r[3].startswith(('SCAN ', 'SEARCH ')) and 'CONSTANT ROW' not in r[3]]
        viewed = re.search(r'\{(gr|busy)\b', marked)
        out.append({'name': name, 'db': 'sqlite', 'sql': sql, 'truth': [at[numbers.index(m[1])] if m[1] else UNKNOWN if not numbers else None if viewed and m[2] in ('c', 'o', 'customers') and not re.search(rf'(\)|\b(t|u|big|orders)) {m[2]}\b', marked) else UNKNOWN for m in lines], 'plan': [[None if v is None else str(v) for v in r] for r in a]})
    return out, left


def statements(path):
    """The statements of a file, each named by the comment above it."""
    out, name, lines = [], None, []
    for line in open(path):
        if line.startswith('-- '): name, lines = line[3:].strip(), []
        else:
            lines.append(line)
            if line.rstrip().endswith(';'): out.append((name, ''.join(lines).rstrip().rstrip(';')))
    return out


def forms(marked):
    """The statement, the same with a copy at every place, and the byte each place starts at."""
    marked = re.sub(r'§\d+', '', marked)
    sql, twin, at, done = '', '', [], 0
    for m in re.finditer(r'\{((?:"[^"]*"|\w+)(?:\.(?:"[^"]*"|\w+))?)(\s+\w+)?\}', marked):
        sql += marked[done:m.start()]; twin += marked[done:m.start()]; done = m.end()
        table, alias = m[1], m[2] or ''
        at.append(len(sql.encode()))
        sql += table + alias
        # A view's tables are not the statement's; a copy keeps the name its columns are written with.
        twin += table + alias if table in ('gr', 'busy') else copy(table, len(at)) + (alias or f' as {table.split(".")[-1]}')
    return sql + marked[done:], twin + marked[done:], at


def explain(db, statements, analyze):
    """The plan of each, or None where the database refuses it."""
    if db == 'postgresql': text = postgres(''.join(f"\\echo @@{i}\nexplain ({'analyze, buffers, ' if analyze else ''}verbose, format json) {q};\n" for i, q in enumerate(statements)))
    else: text = duckdb('.bail off\n.mode list\n.headers off\n' + ''.join(f".print @@{i}\nexplain ({'analyze, ' if analyze else ''}format json) {q};\n" for i, q in enumerate(statements)))
    out = [None] * len(statements)
    for part in text.split('@@')[1:]:
        i, _, answer = part.partition('\n')
        start = min((a for a in (answer.find('['), answer.find('{')) if a >= 0), default=None)
        if start is None: continue
        try: out[int(i)] = json.JSONDecoder().raw_decode(answer[start:])[0]
        except ValueError: pass
    return out


def root(db, plan): return plan[0]['Plan'] if db == 'postgresql' else plan[0] if isinstance(plan, list) else plan['operator'][0]


def under(db, node): return node.get('Plans' if db == 'postgresql' else 'children', [])


def shape(db, node):
    """What a plan does, whatever copy it reads."""
    said = [node.get(k) for k in ('Node Type', 'Relation Name', 'Alias', 'Filter', 'Index Cond', 'Recheck Cond', 'Hash Cond', 'Merge Cond', 'Join Filter', 'Output', 'Sort Key', 'Group Key', 'Subplan Name')] if db == 'postgresql' else [node['name'], {k: v for k, v in node['extra_info'].items() if 'Estim' not in k}]
    return re.sub(r'__\d+', '', json.dumps(said)), [shape(db, c) for c in under(db, node)]


def reads(db, node):
    """The tables it reads, in the plan's order."""
    if db == 'postgresql': own = [node['Relation Name']] if 'Relation Name' in node and node['Node Type'] != 'ModifyTable' else []
    else: own = [t.split('.')[-1].strip('"') for t in [node.get('extra_info', {}).get('Table')] if t]
    return own + [t for c in under(db, node) for t in reads(db, c)]


def slim(db, node):
    if db == 'postgresql': return {k: [slim(db, c) for c in v] if k == 'Plans' else v for k, v in node.items() if k in POSTGRES and v not in (0, '')}
    return {k: [slim(db, c) for c in v] if k == 'children' else {a: b for a, b in v.items() if a in SAID} if k == 'extra_info' else round(v, 7) if isinstance(v, float) else v for k, v in node.items() if k in DUCKDB}


def record(named, analyze):
    """What the tests read of each statement whose two plans are the same, and why the others are left out."""
    out, left = [], []
    if ARGS.sqlite: return lites(named)
    made = [(name, *forms(s)) for name, s in named]
    for db in ('postgresql', 'duckdb'):
        plans, twins = explain(db, [m[1] for m in made], analyze), explain(db, [m[2] for m in made], analyze)
        for (name, sql, _, at), plan, twin in zip(made, plans, twins):
            if plan is None or twin is None: left.append(f'{db} refuses: {name}'); continue
            a, b = root(db, plan), root(db, twin)
            if shape(db, a) != shape(db, b) or reads(db, a) != [re.sub(r'__\d+$', '', t) for t in reads(db, b)]: left.append(f'{db} plans it in another way: {name}'); continue
            copies = [re.search(r'__(\d+)$', t) for t in reads(db, b)]
            if db == 'postgresql': plan = [{'Plan': slim(db, a), **({'Execution Time': plan[0]['Execution Time']} if analyze else {})}]
            else: plan = {'operator': [slim(db, a)], 'query': {'total_time': plan['query']['total_time']}} if analyze else [slim(db, a)]
            out.append({'name': name, 'db': db, 'sql': sql, 'truth': [at[int(c[1]) - 1] if c else None for c in copies], 'plan': plan})
    return out, left


T = {'customers': ['id', 'name', 'country', 'parent_id'], 'orders': ['id', 'customer_id', 'created', 'total', 'note', 'product_id'], 'products': ['id', 'name', 'category', 'price'], 'items': ['id', 'order_id', 'product_id', 'quantity'],
     'events': ['id', 'at', 'kind'], 's2.orders': ['id', 'customer_id', 'created', 'total', 'note', 'product_id'], 'gr': ['id', 'name', 'country', 'parent_id'], 'busy': ['id', 'n']}
NUM = {'id', 'customer_id', 'total', 'product_id', 'category', 'price', 'order_id', 'quantity', 'parent_id', 'n'}
TEXT = {'name': ["'c12'", "'p3'"], 'country': ["'GR'", "'DE'"], 'note': ["'a gift'", "'x'"], 'kind': ["'k1'", "'k2'"]}


def gen(rng):
    weights=[5,7,2,3,2,2,1,1]; places=itertools.count(1)
    def cond(a,cols,q):
        c=rng.choice(cols); x=(a+'.' if q else '')+('"at"' if c=='at' and not q else c)
        if c in NUM: return rng.choice([f'{x} = {rng.choice([3,5,7,40])}',f'{x} > {rng.choice([5,100])}',f'{x} < {rng.choice([100,5])}',f'{x} in (3, 5)',f'{x} between 5 and 40',f'{x} is not null'])
        if c in TEXT: return rng.choice([f"{x} = {rng.choice(TEXT[c])}",f"{x} like '%{rng.choice(['1','g'])}%'"])
        return f"{x} > date '{rng.choice(['2025-03-01','2025-09-01'])}'"
    def select(depth,ctes,outer,want=None):
        """a SELECT and its output columns"""
        k=rng.choice([1,1,2,2,3]); src=[];used=set()
        frm=''
        for i in range(k):
            r=rng.random()
            if ctes and r<.3:
                t,cols=rng.choice(ctes); ref=t
            elif depth<2 and r<.42:
                s,cols=select(depth+1,ctes,[]); ref='('+s+')'; t='d'
            else:
                t=rng.choices(list(T),weights)[0]; cols=T[t]; ref='{'+t
            tbl=ref.startswith('{')
            al=rng.choice(['a','b','o','c','x']) if ref[0]=='(' or rng.random()<.7 else None
            name=al or t.split('.')[-1]
            if name in used:
                al=rng.choice([z for z in 'abcdexyz' if z not in used]); name=al
            used.add(name)
            # The number of the place, wherever its name is written: see `lites`.
            if tbl: name+=f'§{next(places)}'
            item=ref+(f' {name}' if al else name[name.index('§'):] if tbl else '')+('}' if tbl else '')
            if i==0: frm=item
            else:
                l,lc=rng.choice(src); nl=[c for c in lc if c in NUM]; nr=[c for c in cols if c in NUM]
                if nl and nr:
                    j=rng.choice(['join','join','left join','left join','join'])
                    on=f'{name}.{rng.choice(nr)} = {l}.{rng.choice(nl)}'
                    if rng.random()<.25: on+=' and '+cond(name,cols,True)
                    frm+=f' {j} {item} on {on}'
                else: frm+=f' cross join {item}'
            src.append((name,cols))
        q=k>1 or rng.random()<.5
        w=[cond(*rng.choice(src),q) for _ in range(rng.choice([0,1,1,2]))]
        if outer and rng.random()<.8:
            o,oc=rng.choice(outer); a=[c for c in src[0][1] if c in NUM]; b=[c for c in oc if c in NUM]
            if a and b and o.split('§')[0] not in used: w.append(f'{src[0][0]}.{rng.choice(a)} = {o}.{rng.choice(b)}')
        if depth<2 and rng.random()<.35:
            a,ac=rng.choice(src); nn=[c for c in ac if c in NUM]
            if nn:
                form=rng.choice(['in','exists','not in','scalar'])
                if form=='exists':
                    s,_=select(depth+1,ctes,src); w.append(rng.choice(['','not '])+f'exists ({s})')
                else:
                    s,c=select(depth+1,ctes,src if form=='scalar' else [],want=1)
                    x=(a+'.' if q else '')+rng.choice(nn)
                    w.append(f'{x} {form} ({s})' if form!='scalar' else f'{x} > ({s})')
        if want:
            a,ac=src[0]; nn=[c for c in ac if c in NUM]
            c=rng.choice(nn) if nn else None
            if c is None: return select(depth,ctes,outer,want)
            agg=f'max({a}.{c})'
            return f'select {agg} from {frm}'+(' where '+' and '.join(w) if w else ''),[c]
        cols=[];sel=[]
        if rng.random()<.12 and k==1: sel=['*'];cols=list(src[0][1])
        else:
            for _ in range(rng.choice([1,2,3])):
                a,ac=rng.choice(src); c=rng.choice(ac)
                if c in cols or c=='at': continue
                cols.append(c); sel.append((a+'.' if q else '')+c)
            if not sel: a,ac=src[0]; cols=[ac[0]]; sel=[f'{a}.{ac[0]}']
        tail=''
        if sel!=['*'] and rng.random()<.2:
            tail=' group by '+', '.join(sel); sel=sel+['count(*) as n']; cols=cols+(['n'] if 'n' not in cols else []); 
            if len(set(cols))!=len(sel): tail='';sel=sel[:-1]
        s=f"select {', '.join(sel)} from {frm}"+(' where '+' and '.join(w) if w else '')+tail
        return s,cols
    ctes=[];w=[]
    if rng.random()<.4:
        for i in range(rng.choice([1,2])):
            s,c=select(1,list(ctes),[]); nm=rng.choice(['t','u','orders','big'])
            if any(x[0]==nm for x in ctes): continue
            w.append(f"{nm} as {rng.choice(['','','materialized ','not materialized '])}({s})"); ctes.append((nm,c))
    s,c=select(0,ctes,[])
    if rng.random()<.2:
        s2,c2=select(0,ctes,[])
        k=min(len(c),len(c2))
        s=f'select {", ".join(c[:1])} from ({s}) q1 {rng.choice(["union all","union","except"])} select {", ".join(c2[:1])} from ({s2}) q2'
        if (c[0] in NUM)!=(c2[0] in NUM) or 'created' in(c[0],c2[0]): s,c=select(0,ctes,[])
    elif rng.random()<.4: s+=rng.choice([' order by 1',' order by 1 limit 10',' limit 10'])
    return ('with '+', '.join(w)+' ' if w else '')+s+';'


def write(path, recorded):
    with open(path, 'w') as f: f.write('[\n' + ',\n'.join(json.dumps(r, separators=(',', ':')) for r in recorded) + '\n]\n')


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--sqlite', action='store_true', help='SQLite alone, which needs no database')
    p.add_argument('--postgres', help='a connection string of a throwaway database')
    p.add_argument('--duckdb', help='a throwaway file')
    p.add_argument('what', choices=('setup', 'record', 'random'))
    p.add_argument('rest', nargs='*')
    ARGS = p.parse_args()
    if ARGS.what == 'setup': setup()
    elif ARGS.what == 'record':
        named = statements(ARGS.rest[0])
        if ARGS.sqlite:
            rng = random.Random(5)
            named += [(f'made up {i}', s) for i, s in enumerate(gen(rng)[:-1] for _ in range(300)) if len(s) < 420][:60]
        found, left = record(named, True)
        print(*left, sep='\n')
        write(ARGS.rest[1], found)
    else:
        seed, count = int(ARGS.rest[0]), int(ARGS.rest[1])

        def batch(k):
            rng = random.Random(seed + k)
            return record([(f'{seed + k}/{i}', gen(rng)[:-1]) for i in range(200)], False)
        with ThreadPoolExecutor(3) as pool: parts = list(pool.map(batch, range(max(1, count // 200))))
        found = [r for p in parts for r in p[0]]
        left = [why for p in parts for why in p[1]]
        print(f'{len(found)} plans, {len(left)} left out, such as', *left[:5], sep='\n')
        write(ARGS.rest[2], found)
