import React from "react";

export interface Settlement {
  id: string;
  period: string;
  amount: string;
  status: string;
}

export interface SettlementsProps {
  settlements: Settlement[];
  onDownloadStatement: (settlement: Settlement) => void;
}

export function Settlements({ settlements, onDownloadStatement }: SettlementsProps) {
  return (
    <section aria-labelledby="settlements-heading">
      <h2 id="settlements-heading">Settlements</h2>
      <table>
        <thead>
          <tr>
            <th scope="col">Period</th>
            <th scope="col">Amount</th>
            <th scope="col">Status</th>
            <th scope="col">Statement</th>
          </tr>
        </thead>
        <tbody>
          {settlements.map((settlement) => (
            <tr key={settlement.id}>
              <td>{settlement.period}</td>
              <td>{settlement.amount}</td>
              <td>{settlement.status}</td>
              <td>
                <button
                  type="button"
                  className="statement-download-button"
                  aria-label={`Download settlement statement for ${settlement.period}`}
                  onClick={() => onDownloadStatement(settlement)}
                >
                  Download statement
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

export default Settlements;
