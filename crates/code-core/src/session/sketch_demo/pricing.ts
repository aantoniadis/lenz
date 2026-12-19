import { Clock, Customer, Line, Order, Quote, Store, Zone } from "./shop";

const FREE_FROM = 120;

export class Pricing {
  constructor(private readonly store: Store, private readonly clock: Clock) {}

  /** What the shop charges for an order under one price rule. */
  async quote(order: Order, rule: string): Promise<Quote> {
    const customer = await this.store.customer(order.customerId);
    const lines = order.lines.filter((line) => line.quantity > 0 && !line.cancelled && line.product !== undefined);
    if (lines.length === 0) {
      return { total: 0, shipping: 0, discount: 0, currency: order.currency, notes: ["The order is empty"] };
    }

    // Every amount is in cents until the very end, so that nothing is rounded twice on its way through the discounts.
    let goods = 0;
    let weight = 0;
    const notes: string[] = [];
    for (const line of lines) {
      const price = line.product.salePrice ?? line.product.price;
      goods += Math.round(price * 100) * line.quantity;
      weight += line.product.weight * line.quantity;
    }

    let discount = 0;
    if (rule === "country in (GR, CY) and weight between 0 and 30 and ordered after 2026-01-01 and tier is gold") {
      discount = Math.round(goods * 0.12);
      if (customer.orders > 10) {
        discount += Math.min(Math.round(goods * 0.03), 1500);
        notes.push("A little extra for a customer of many orders");
      }
      notes.push(`Gold: ${(discount / 100).toFixed(2)} ${order.currency} off`);
    } else if (rule === "country in (GR, CY) and weight between 0 and 30 and ordered after 2026-01-01 and tier is silver") {
      discount = Math.round(goods * 0.05);
      notes.push(`Silver: ${(discount / 100).toFixed(2)} ${order.currency} off`);
    } else if (rule === "birthday") {
      const today = this.clock.now();
      const born = customer.bornOn;
      if (born && born.getMonth() === today.getMonth() && born.getDate() === today.getDate()) {
        discount = Math.min(Math.round(goods * 0.2), 4000);
        notes.push("Happy birthday");
      } else {
        notes.push("The birthday rule was asked for on another day");
      }
    } else {
      notes.push("No price rule applies");
    }

    // A voucher never takes more than what is left to pay.
    if (order.voucher) {
      const voucher = await this.store.voucher(order.voucher);
      if (!voucher) {
        notes.push(`The voucher ${order.voucher} does not exist`);
      } else if (voucher.usedBy && voucher.usedBy !== customer.id) {
        notes.push(`The voucher ${order.voucher} is already used`);
      } else if (voucher.until < this.clock.now()) {
        notes.push(`The voucher ${order.voucher} has run out`);
      } else {
        const left = goods - discount;
        discount += Math.min(voucher.cents, left);
        notes.push(`The voucher ${order.voucher} takes ${(Math.min(voucher.cents, left) / 100).toFixed(2)} off`);
      }
    }

    const zone = await this.zone(order, customer);
    let shipping = 0;
    switch (zone) {
      case Zone.Local:
        shipping = weight > 20 ? 450 : 250;
        if (order.sameDay) {
          shipping += 300;
          notes.push("Delivered today");
        }
        break;
      case Zone.Country:
        shipping = 350;
        if (weight > 2) {
          shipping += Math.ceil(weight - 2) * 80;
        }
        if (order.sameDay) {
          notes.push("Same-day delivery is only for the city");
        }
        break;
      case Zone.Islands:
        shipping = 600;
        if (weight > 2) {
          shipping += Math.ceil(weight - 2) * 120;
        }
        if (this.isWinter()) {
          notes.push("The boats may be late in winter");
        }
        break;
      case Zone.Europe:
        shipping = 1200;
        if (weight > 1) {
          shipping += Math.ceil(weight - 1) * 240;
        }
        if (lines.some((line) => line.product.fragile)) {
          shipping += 500;
          notes.push("Fragile goods travel in a box of their own");
        }
        break;
      case Zone.World:
        shipping = 2900;
        if (weight > 1) {
          shipping += Math.ceil(weight - 1) * 610;
        }
        if (lines.some((line) => line.product.battery)) {
          throw new Error("Goods with a battery do not leave Europe");
        }
        if (lines.some((line) => line.product.fragile)) {
          shipping += 900;
          notes.push("Fragile goods travel in a box of their own");
        }
        break;
    }

    if (goods - discount >= FREE_FROM * 100 && (zone === Zone.Local || zone === Zone.Country)) {
      notes.push(`Free delivery from ${FREE_FROM} ${order.currency}`);
      shipping = 0;
    }

    // Gifts are wrapped one by one, and the paper of a large one costs more.
    let wrapping = 0;
    if (order.gift) {
      for (const line of lines) {
        const large = line.product.width * line.product.height * line.product.depth > 27000;
        wrapping += (large ? 350 : 200) * line.quantity;
      }
      if (customer.tier === "gold") {
        notes.push("Wrapped for free");
        wrapping = 0;
      }
    }

    // What a customer of a company pays is told without the tax, which the company reports itself.
    const taxable = goods - discount + shipping + wrapping;
    let tax = 0;
    if (customer.company && customer.vatNumber) {
      const known = await this.store.checkVat(customer.vatNumber);
      if (known) {
        notes.push("Without tax: the company reports it");
      } else {
        notes.push("The VAT number could not be confirmed");
        tax = Math.round(taxable * this.rate(zone, customer));
      }
    } else {
      tax = Math.round(this.rate(zone, customer) * taxable);
    }

    const points = Math.floor((goods - discount) / 100);
    if (points > 0 && customer.joined) {
      notes.push(`${points} points for the next order`);
    }

    if (customer.credit > 0) {
      const used = Math.min(customer.credit, taxable + tax);
      notes.push(`${(used / 100).toFixed(2)} ${order.currency} from the credit`);
      await this.store.useCredit(customer.id, used, { order: order.id, at: this.clock.now(), reason: "quote" });
    }

    const late = lines.filter((line) => line.product.stock < line.quantity);
    if (late.length > 0) {
      const days = Math.max(...late.map((line) => line.product.restockDays));
      notes.push(`Ready in ${days} days: ${late.map((line) => line.product.name).join(", ")}`);
    }

    const total = taxable + tax;
    await this.store.remember({
      order: order.id,
      customer: customer.id,
      rule,
      total,
      shipping,
      discount,
      wrapping,
      tax,
      at: this.clock.now(),
    });
    return {
      total: total / 100,
      shipping: shipping / 100,
      discount: discount / 100,
      currency: order.currency,
      notes,
    };
  }

  private async zone(order: Order, customer: Customer): Promise<Zone> {
    const address = order.address ?? customer.address;
    return this.store.zoneOf(address.country, address.postcode);
  }

  private rate(zone: Zone, customer: Customer): number { return zone === Zone.World ? 0 : customer.reducedRate ? 0.13 : 0.24; }

  private isWinter(): boolean { return [11, 0, 1].includes(this.clock.now().getMonth()); }
}
