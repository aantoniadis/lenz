-- The statements whose plans `plans.json` holds, recorded by `scripts/plan-marks.py`. Braces mark each place that
-- names a table, with its alias; they are not sent to the database.
-- one table
select * from {orders} where total > 990;
-- quoted names and a schema
select "The Note" from {"Order Notes" n} join {s2.orders o} on o.id = n.id where o.total < 20;
-- the same table in two schemas
select a.id from {orders a} join {s2.orders b} on a.id = b.id where a.total > 900 and b.note = 'a gift';
-- same table name, no alias, two schemas
select count(*) from {orders} where id in (select id from {s2.orders} where total = 7);
-- joined to itself
select c.name, p.name as parent from {customers c} join {customers p} on p.id = c.parent_id where c.country = 'GR';
-- joined to itself, conditions on both
select a.id, b.id from {customers a} join {customers b} on a.parent_id = b.id where a.name like 'c12%' and b.country = 'GR';
-- joined to itself, three times
select a.name, b.name, c.name from {customers a} left join {customers b} on b.id = a.parent_id left join {customers c} on c.id = b.parent_id where a.id < 500;
-- pairs of a kind: nothing tells them apart
select count(*) from {customers a}, {customers b} where a.name = b.name and a.country = 'GR' and b.country = 'GR';
-- one alias in two scopes
with big as (select o.customer_id, sum(o.total) as spent from {orders o} where o.created >= date '2026-01-01' and o.note like '%gift%' group by o.customer_id)
select c.name, b.spent, (select count(*) from {orders x} where x.customer_id = c.id) as n
from {customers c} join big b on b.customer_id = c.id
left join {orders o} on o.customer_id = c.id and o.total > 990
where c.country = 'GR' order by b.spent desc limit 10;
-- one alias in three scopes
select (select max(o.total) from {orders o} where o.product_id = 3), (select min(o.id) from {orders o} where o.total = 5), count(*) from {orders o} where o.note = 'a gift';
-- a CTE used once
with gifts as (select id, customer_id from {orders} where note = 'a gift') select c.name, count(*) from gifts g join {customers c} on c.id = g.customer_id group by c.name order by 2 desc limit 5;
-- a CTE used twice
with t as (select customer_id, sum(total) s from {orders} group by customer_id) select a.customer_id from t a join t b on a.s = b.s and a.customer_id < b.customer_id where a.s > 14000;
-- a CTE named like a table
with orders as (select * from {s2.orders} where total > 500) select c.name from orders o join {customers c} on c.id = o.customer_id where c.country = 'GR';
-- nested CTEs
with a as (select id, customer_id, total from {orders} where total > 900), b as (select customer_id as id, count(*) n from a group by customer_id having count(*) > 1) select c.name, b.n from b join {customers c} using (id) join {orders o} on o.customer_id = c.id where o.product_id = 9;
-- a view
select g.name, count(o.id) from {gr g} join {orders o} on o.customer_id = g.id group by g.name;
-- a view beside its own table
select c.name, b.n from {busy b} join {customers c} on c.id = b.id where c.country = 'GR';
-- a view beside its own table, nothing said of either
select b.n, c.name from {busy b} left join {customers c} on c.id = b.id;
-- a view, and its table joined to itself
select g.name from {gr g} join {customers p} on p.id = g.parent_id where p.country = 'DE';
-- partitions
select kind, count(*) from {events e} where e.at < date '2025-09-01' group by kind;
-- one partition left
select count(*) from {events} where "at" = date '2025-03-04';
-- partitions twice
select a.kind, count(*) from {events a} join {events b} on a.id = b.id where a.kind = 'k1' and b.at > date '2025-08-01' group by a.kind;
-- UNION ALL of one table
select id, 'low' from {orders} where total < 3 union all select id, 'high' from {orders} where total > 997 union all select id, 'gift' from {orders} where note = 'a gift' and total = 501;
-- UNION
select customer_id from {orders o} where o.total > 990 union select id from {customers c} where c.country = 'GR' order by 1;
-- UNION ALL, two branches the same
select id from {orders} where total < 3 union all select id from {orders} where total < 3;
-- EXCEPT
select id from {customers} except select customer_id from {orders} where total < 500;
-- EXISTS
select c.name from {customers c} where exists (select 1 from {orders o} where o.customer_id = c.id and o.total > 998) and c.country = 'DE';
-- NOT EXISTS on the same table
select c.name from {customers c} where not exists (select 1 from {customers d} where d.parent_id = c.id) and c.id < 900;
-- IN
select count(*) from {items} where order_id in (select id from {orders} where note = 'a gift') and quantity = 3;
-- NOT IN
select count(*) from {products} where id not in (select product_id from {orders} where total > 5);
-- correlated subquery
select c.id, (select sum(o.total) from {orders o} where o.customer_id = c.id) from {customers c} where c.id < 50;
-- correlated on its own table
select o.id from {orders o} where o.total > (select avg(i.total) + 499 from {orders i} where i.product_id = o.product_id) and o.id < 30;
-- scalar subquery on its own table
select count(*) from {orders} where total = (select max(total) from {orders});
-- two scalar subqueries, no aliases
select (select count(*) from {orders} where total > 900), (select count(*) from {orders} where product_id = 7);
-- window functions
select * from (select o.id, row_number() over (partition by o.customer_id order by o.total desc) rn from {orders o} where o.created > date '2026-06-01') t where rn = 1 order by id limit 20;
-- a window over a join
select c.country, sum(o.total) over (partition by c.country order by o.id) from {customers c} join {orders o} on o.customer_id = c.id where o.total = 77 order by 1;
-- LATERAL
select c.id, l.id from {customers c} cross join lateral (select o.id from {orders o} where o.customer_id = c.id order by o.total desc limit 2) l where c.country = 'GR';
-- a derived table with GROUP BY, grouped again
select n, count(*) from (select customer_id, count(*) n from {orders} group by customer_id) t group by n order by n;
-- four tables
select p.name, sum(i.quantity * p.price) from {items i} join {orders o} on o.id = i.order_id join {products p} on p.id = i.product_id join {customers c} on c.id = o.customer_id where c.country = 'GR' and o.created between date '2025-03-01' and date '2025-04-01' group by p.name having sum(i.quantity) > 3 order by 2 desc;
-- comma joins
select count(*) from {items i}, {orders o}, {products p} where i.order_id = o.id and i.product_id = p.id and p.category = 4 and o.total > 600;
-- columns without their table
select name, total from {customers} join {orders} on customer_id = customers.id where country = 'GR' and note = 'a gift';
-- columns without their table, joined to itself through CTEs
with a as (select customer_id, max(created) last from {orders} where product_id = 5 group by customer_id), b as (select customer_id, min(created) first from {orders} where product_id = 6 group by customer_id) select * from a full join b using (customer_id);
-- transitive condition
select a.total, b.note from {orders a} join {s2.orders b} on a.id = b.id where a.id < 100;
-- transitive condition on one table
select a.total, b.note from {orders a} join {orders b} on a.id = b.id where a.id < 100;
-- transitive condition, the same columns
select a.total + b.total from {orders a} join {orders b} on a.id = b.id where a.id < 100;
-- DISTINCT
select distinct o.customer_id from {orders o} join {items i} on i.order_id = o.id where i.quantity = 5 order by 1 limit 100;
-- deep nesting
select count(*) from {customers} where id in (select customer_id from {orders} where id in (select order_id from {items} where product_id in (select id from {products} where category = 2)) and total > 800);
-- FULL and RIGHT joins
select count(*) from {customers c} right join {orders o} on o.customer_id = c.id and c.country = 'GR' full join {products p} on p.id = o.product_id;
-- a self join of three levels in one CTE and out of it
with recursive up(id, parent_id, depth) as (select id, parent_id, 0 from {customers} where id = 19999 union all select c.id, c.parent_id, up.depth + 1 from {customers c} join up on c.id = up.parent_id) select up.depth, k.name from up join {customers k} on k.id = up.id;
-- never true
select a.id from {orders a} where a.total > 990 union all select b.id from {orders b} where 1 = 0;
-- a join that is not needed
select o.id from {orders o} left join {customers c} on c.id = o.customer_id where o.total = 1;
-- a self join that is not needed
select a.name from {customers a} left join {customers b} on b.id = a.parent_id where a.country = 'GR';
-- OR over an index
select count(*) from {orders o} where o.customer_id = 5 or o.id = 77;
-- a CTE used twice with a condition each
with t as not materialized (select id, customer_id, total from {orders} where note = 'a gift') select (select count(*) from t where total > 900), (select count(*) from t where customer_id = 12);
-- aggregates filtered and distinct
select product_id, count(distinct customer_id), sum(total) filter (where note = 'x') from {orders} group by product_id order by 1;
-- grouping sets
select country, parent_id, count(*) from {customers} where parent_id < 40 group by grouping sets ((country), (parent_id));
